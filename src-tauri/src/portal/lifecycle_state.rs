// 职责：管理 STA 原生槽、15 秒启动看门狗和资源守护释放。
// 输入：注册表准入决策、启动回调及主窗生命周期。
// 输出：释放确认、导航诊断和工作区状态快照。
use super::*;
use crate::models::{PortalChange, PortalDiagnostic};
use crate::portal::{
    sniffer,
    tab_registry::{Admission, Registry},
    webview_win::{self, Context},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    time::{Duration, Instant},
};

pub(super) struct Slot {
    pub ctx: Context,
    pub native: Option<Rc<Native>>,
    pub deadline: Instant,
    pub verified: bool,
    pub blank_seen: bool,
    pub visible: bool,
    pub committed: Option<String>,
    pub opener: Option<String>,
    pub pending: Option<u64>,
    pub document_seq: u64,
    pub requested: Option<String>,
}

pub(super) struct State {
    pub tabs: Registry,
    pub slots: BTreeMap<String, Slot>,
    pub openers: BTreeMap<String, String>,
    pub viewport: PortalViewport,
    pub layout_seq: Option<u32>,
    pub occluded: bool,
    pub guard: Option<String>,
    pub errors: BTreeMap<String, PortalDiagnostic>,
}

thread_local! {
    pub(super) static STORE: RefCell<State> = RefCell::new(State {
        tabs: Registry::default(), slots: BTreeMap::new(), openers: BTreeMap::new(),
        viewport: PortalViewport { x: 0., y: 0., width: 0., height: 0. },
        layout_seq: None, occluded: false, guard: None, errors: BTreeMap::new(),
    });
}

pub(super) fn changed(app: &AppHandle) {
    STORE.with_borrow_mut(|state| state.tabs.changed());
    super::super::notify(app, PortalChange::default());
}

pub(super) fn close_slot(app: &AppHandle, tab: &str, status: Status, forget: bool) {
    let slot = STORE.with_borrow_mut(|state| {
        state.tabs.begin_close(tab, status);
        if forget {
            state.openers.remove(tab);
        }
        if status != Status::Error {
            state.errors.remove(tab);
        }
        state.slots.remove(tab)
    });
    if let Some(slot) = slot {
        sniffer::invalidate(app, tab, slot.ctx.generation, forget);
        if let Some(native) = slot.native {
            native.shutdown(&slot.ctx);
            crate::portal::url_policy::release_browser_route(slot.ctx.generation);
        }
        // An outstanding builder owns its reservation until its STA completion cleans up.
    } else if forget {
        sniffer::invalidate(app, tab, 0, true);
    }
}

pub(in crate::portal) fn closed(ctx: &Context) {
    crate::portal::url_policy::release_browser_route(ctx.generation);
    STORE.with_borrow_mut(|state| state.tabs.finish_close(ctx.generation));
    if !guard(&ctx.app) {
        ensure(&ctx.app);
    }
}

pub(super) fn fail(app: &AppHandle, tab: &str, error: PortalDiagnostic) {
    diagnostics::warning(&error);
    STORE.with_borrow_mut(|state| {
        state.errors.insert(tab.into(), error);
    });
    close_slot(app, tab, Status::Error, false);
    changed(app);
}

pub(super) fn release(app: &AppHandle, guard: Option<String>) {
    let ids = STORE.with_borrow_mut(|state| {
        if state.tabs.active.is_none() && state.slots.is_empty() && state.guard == guard {
            return None;
        }
        state.tabs.release();
        state.guard = guard;
        state.errors.clear();
        state.openers.clear();
        state.layout_seq = None;
        state.occluded = false;
        Some(state.slots.keys().cloned().collect::<Vec<_>>())
    });
    if let Some(ids) = ids {
        app.state::<Portal>().cancel_window_jobs();
        sniffer::invalidate_all(app);
        for id in ids {
            close_slot(app, &id, Status::Sleeping, false);
        }
        changed(app);
    }
}

pub(super) fn guard(app: &AppHandle) -> bool {
    let simulated = app
        .state::<Portal>()
        .config
        .smoke_guard_flag
        .as_ref()
        .is_some_and(|p| p.is_file());
    let snapshot = app.state::<crate::state::AppState>().guard.status();
    if simulated || snapshot.editor_active {
        let editor = if simulated {
            "Adobe Premiere Pro.exe".into()
        } else {
            snapshot
                .active_editor_name
                .unwrap_or_else(|| "剪辑软件".into())
        };
        release(app, Some(editor));
        true
    } else {
        let changed_state = STORE.with_borrow_mut(|state| state.guard.take().is_some());
        if changed_state {
            changed(app);
        }
        false
    }
}

pub(super) fn ensure(app: &AppHandle) {
    if guard(app) {
        return;
    }
    let admission = STORE.with_borrow_mut(|state| {
        let id = state.tabs.active.clone()?;
        let tab = state.tabs.tab(&id)?;
        if tab.kind != PortalTabKind::Web
            || tab.status == Status::Error
            || state.slots.contains_key(&id)
        {
            return None;
        }
        Some((state.tabs.admit(&id), id, state.tabs.epoch.clone()))
    });
    match admission {
        Some((Admission::Evict(id), _, _)) => close_slot(app, &id, Status::Sleeping, false),
        Some((Admission::Reserved(generation), tab_id, workspace_epoch)) => {
            let ctx = Context {
                app: app.clone(),
                config: app.state::<Portal>().config.clone(),
                workspace_epoch,
                tab_id,
                generation,
            };
            STORE.with_borrow_mut(|state| {
                state.errors.remove(&ctx.tab_id);
                let opener = state.openers.get(&ctx.tab_id).cloned();
                let tab = state.tabs.tab_mut(&ctx.tab_id).unwrap();
                tab.status = Status::Booting;
                tab.suspended = false;
                state.slots.insert(
                    ctx.tab_id.clone(),
                    Slot {
                        ctx: ctx.clone(),
                        native: None,
                        deadline: Instant::now() + Duration::from_secs(30),
                        verified: false,
                        blank_seen: false,
                        visible: false,
                        committed: None,
                        opener,
                        pending: None,
                        document_seq: 0,
                        requested: None,
                    },
                );
            });
            super::super::monitor(app);
            if let Err(error) = webview_win::create(ctx.clone()) {
                fail(app, &ctx.tab_id, error);
                closed(&ctx);
            }
            changed(app);
        }
        _ => {}
    }
}
