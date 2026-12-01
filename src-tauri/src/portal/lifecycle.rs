// 职责：管理唯一素材网控制器、休眠、避让及标签快照。
// 输入：主线程视口与标签命令、资源守护状态和原生浏览器事件。
// 输出：状态快照和与代次绑定的原生视图生命周期。
#[path = "lifecycle_callbacks.rs"]
mod callbacks;
#[path = "lifecycle_state.rs"]
mod state;
pub(super) use callbacks::{
    browser_failed, commit, follow_popup, navigation_completed, navigation_failed,
    navigation_starting, ready, still_starting,
};
use callbacks::{layout, window_geometry};
use state::{changed, fail, guard, start, transition};
pub(crate) use state::{monitor_needed, snapshot, tick};

use std::{cell::RefCell, collections::BTreeMap, rc::Rc, time::Instant};

use tauri::{AppHandle, Manager};

use super::{
    boot_gate::BootGate,
    diagnostics,
    webview_win::{self, Native},
    Portal,
};
use crate::models::{
    IpcError, PortalDiagnostic, PortalNavigation, PortalSite, PortalTabView, PortalViewport,
    PortalViewportStatus as Status,
};

#[derive(Clone)]
struct Selection {
    site: PortalSite,
    viewport: PortalViewport,
    target: String,
}

#[derive(Default)]
struct Slot {
    boot: BootGate,
    native: Option<Rc<Native>>,
    selected: Option<Selection>,
    committed_site: Option<String>,
    navigation: Option<u64>,
    revision: u64,
    hidden: Option<Instant>,
    tabs: BTreeMap<String, PortalTabView>,
    status: Status,
    diagnostic: Option<PortalDiagnostic>,
    guard_process: Option<String>,
}

// COM objects never leave the event-loop STA. Only DTOs leave through snapshots.
thread_local! {
    static SLOT: RefCell<Slot> = RefCell::new(Slot::default());
}

pub(super) fn download_source(generation: u64) -> Option<(PortalSite, String)> {
    SLOT.with_borrow(|slot| {
        let active = slot.selected.as_ref()?;
        let tab = slot.tabs.get(&active.site.id)?;
        (slot.boot.generation == generation
            && slot.hidden.is_none()
            && slot.native.is_some()
            && slot.committed_site.as_ref() == Some(&active.site.id))
        .then(|| (active.site.clone(), tab.url.clone()))
    })
}

pub(super) fn sniffer_active(generation: u64) -> bool {
    SLOT.with_borrow(|slot| slot.boot.generation == generation && slot.native.is_some()
        && slot.selected.is_some() && slot.hidden.is_none())
}

pub(super) fn sniffer_feedback(generation: u64, id: &str, state: &str, message: &str) {
    let native = SLOT.with_borrow(|slot| {
        (slot.boot.generation == generation).then(|| slot.native.clone()).flatten()
    });
    if let Some(native) = native {
        native.sniffer_feedback(id, state, message);
    }
}

pub(super) fn consume_download(ctx: &webview_win::Context, id: u64) -> bool {
    SLOT.with_borrow(|slot| {
        ctx.generation == slot.boot.generation
            && slot.navigation == Some(id)
            && slot
                .native
                .as_ref()
                .is_some_and(|view| view.consume_download(id))
    })
}

fn select(
    app: &AppHandle,
    site: PortalSite,
    resume_url: Option<String>,
    viewport: PortalViewport,
) -> Result<bool, IpcError> {
    let portal = app.state::<Portal>();
    let config = &portal.config;
    let resume = resume_url
        .as_deref()
        .and_then(|url| webview_win::navigation_url(config, url));
    let home = config
        .mock
        .as_ref()
        .map(url::Url::as_str)
        .unwrap_or(&site.url);
    let home = webview_win::navigation_url(config, home)
        .ok_or_else(|| IpcError::new("portal_site", "此素材网址不在允许范围内"))?;
    Ok(SLOT.with_borrow_mut(|slot| {
        let same = slot
            .selected
            .as_ref()
            .is_some_and(|old| old.site.id == site.id);
        let target = slot
            .selected
            .as_ref()
            .filter(|_| same)
            .map(|old| old.target.clone())
            .or_else(|| slot.tabs.get(&site.id).map(|tab| tab.url.clone()))
            .unwrap_or_else(|| resume.unwrap_or(home).into());
        slot.selected = Some(Selection {
            site,
            viewport,
            target,
        });
        slot.hidden = None;
        if !same {
            slot.committed_site = None;
            slot.navigation = None;
            slot.revision = slot.revision.wrapping_add(1);
        }
        same
    }))
}

pub(crate) fn activate(
    app: &AppHandle,
    site: PortalSite,
    resume_url: Option<String>,
    viewport: PortalViewport,
    retry: bool,
) -> Result<(), IpcError> {
    if !viewport.valid() {
        return Err(IpcError::new("portal_viewport", "素材网视口无效"));
    }
    let same = select(app, site, resume_url, viewport)?;
    if !same {
        super::sniffer::invalidate(app, false);
    }
    if guard(app) {
        if !same {
            changed(app);
        }
        return Ok(()); // The authoritative Guard reason is in the workspace snapshot.
    }
    let (native, target, committed) = SLOT.with_borrow(|slot| {
        (
            slot.native.clone(),
            slot.selected.as_ref().unwrap().target.clone(),
            slot.committed_site.is_some(),
        )
    });
    let outcome = if let Some(native) = native {
        if !same || retry && !committed {
            transition(app, Status::Booting);
            native
                .visibility(false)
                .and_then(|()| native.navigate(&target))
        } else if committed {
            show(app, &native, viewport)
        } else {
            transition(app, Status::Booting);
            layout(app, &native, viewport, true).map(|_| ())
        }
    } else {
        // Reset an outstanding boot on an explicit retry or when changing its owner.
        if !same || retry {
            SLOT.with_borrow_mut(|slot| slot.boot.invalidate());
            webview_win::cancel_startup();
        }
        start(app)
    };
    if let Err(error) = outcome {
        fail(app, error);
    }
    Ok(())
}

fn show(app: &AppHandle, view: &Native, viewport: PortalViewport) -> Result<(), PortalDiagnostic> {
    let shown = layout(app, view, viewport, false)?;
    transition(
        app,
        if shown {
            Status::Ready
        } else {
            Status::Booting
        },
    );
    Ok(())
}

pub(crate) fn resize(app: &AppHandle, viewport: PortalViewport) -> Result<(), IpcError> {
    if !viewport.valid() {
        return Err(IpcError::new("portal_viewport", "素材网视口无效"));
    }
    let (native, hide) = SLOT.with_borrow_mut(|slot| {
        if let Some(selected) = slot.selected.as_mut() {
            selected.viewport = viewport;
        }
        (
            slot.native.clone(),
            slot.hidden.is_some() || slot.committed_site.is_none(),
        )
    });
    if let Some(native) = native {
        let outcome = if hide {
            layout(app, &native, viewport, true).map(|_| ())
        } else {
            show(app, &native, viewport)
        };
        if let Err(error) = outcome {
            fail(app, error.clone());
            return Err(diagnostics::ipc(error));
        }
    }
    Ok(())
}

pub(crate) fn hide(app: &AppHandle) -> Result<(), IpcError> {
    let native = SLOT.with_borrow_mut(|slot| {
        if slot.native.is_some() {
            slot.hidden.get_or_insert_with(Instant::now);
        }
        slot.native.clone()
    });
    // A detached pane must not accept a late startup callback.
    let Some(native) = native else {
        return sleep(app);
    };
    if let Err(error) = native.visibility(false) {
        fail(app, error.clone());
        return Err(diagnostics::ipc(error));
    }
    if SLOT.with_borrow(|slot| slot.committed_site.is_none()) {
        return sleep(app);
    }
    transition(app, Status::Sleeping);
    Ok(())
}

pub(crate) fn sleep(app: &AppHandle) -> Result<(), IpcError> {
    state::reset(app, Status::Sleeping, None, None, false);
    Ok(())
}

pub(crate) fn forget(app: &AppHandle, id: &str) -> Result<(), IpcError> {
    let active = SLOT.with_borrow_mut(|slot| {
        slot.tabs.remove(id);
        slot.selected.as_ref().is_some_and(|s| s.site.id == id)
    });
    if active {
        sleep(app)
    } else {
        changed(app);
        Ok(())
    }
}

pub(crate) fn navigate(app: &AppHandle, action: PortalNavigation) -> Result<(), IpcError> {
    if guard(app) {
        return Ok(());
    }
    let native = SLOT.with_borrow(|slot| slot.native.clone());
    let Some(native) = native else {
        return Err(IpcError::new("portal_webview", "请先唤醒素材网浏览器。"));
    };
    if let Err(error) = native.action(action) {
        fail(app, error.clone());
        return Err(diagnostics::ipc(error));
    }
    Ok(())
}
