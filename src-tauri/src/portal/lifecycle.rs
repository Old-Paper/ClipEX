// 职责：串行裁决主窗标签、导航、释放与原生布局命令。
// 输入：经过主窗认证的 IPC 及当前工作区 epoch。
// 输出：更新的轻量状态、布局确认及有界的原生槽位。
#[path = "lifecycle_callbacks.rs"]
mod callbacks;
#[path = "lifecycle_state.rs"]
mod state;

#[path = "lifecycle_boot.rs"]
mod boot;
#[path = "lifecycle_document.rs"]
mod document;
pub(super) use boot::*;
pub(super) use callbacks::*;
pub(super) use document::*;
#[path = "lifecycle_commands.rs"]
mod commands;
#[path = "lifecycle_layout.rs"]
mod layout;
pub(crate) use boot::{monitor_needed, tick};
use callbacks::navigate_to;
use commands::open;
pub(crate) use commands::{go, navigate};
pub(crate) use document::snapshot;
pub(crate) use layout::resize;
use layout::show_active;
use state::{changed, close_slot, ensure, fail, guard, release, STORE};
use std::rc::Rc;
use tauri::{AppHandle, Manager};

use super::{diagnostics, tab_registry::stale, viewport_layout, webview_win::Native, Portal};
use crate::models::{
    IpcError, PortalLayoutAck, PortalNavigation, PortalTabKind, PortalTabView, PortalViewport,
    PortalViewportStatus as Status,
};

const HIDDEN_VIEWPORT: PortalViewport = PortalViewport {
    x: 0.,
    y: 0.,
    width: 0.,
    height: 0.,
};

pub(crate) fn validate_tab(_: &AppHandle, epoch: &str, tab: &str) -> Result<(), IpcError> {
    STORE.with_borrow(|state| state.tabs.validate(epoch, Some(tab)))
}

fn active(epoch: &str, tab: &str) -> Result<(), IpcError> {
    STORE.with_borrow(|state| {
        state.tabs.validate(epoch, Some(tab))?;
        (state.tabs.active.as_deref() == Some(tab))
            .then_some(())
            .ok_or_else(stale)
    })
}

fn hide_others(app: &AppHandle, owner: &str) {
    let views = STORE.with_borrow_mut(|state| {
        let mut views = Vec::new();
        for (id, slot) in &mut state.slots {
            if id != owner {
                slot.visible = false;
                if let Some(view) = &slot.native {
                    views.push((id.clone(), view.clone()));
                }
                if let Some(tab) = state.tabs.tab_mut(id) {
                    if tab.status == Status::Ready {
                        tab.status = Status::Sleeping;
                    }
                }
            }
        }
        views
    });
    for (id, view) in views {
        if let Err(error) = view.visibility(false) {
            fail(app, &id, error);
        }
    }
}

pub(crate) fn new_tab(app: &AppHandle, epoch: &str) -> Result<PortalTabView, IpcError> {
    if guard(app) {
        return Err(stale());
    }
    let tab = STORE.with_borrow_mut(|state| {
        state.tabs.validate(epoch, None)?;
        state.tabs.new_tab()
    })?;
    hide_others(app, &tab.tab_id);
    changed(app);
    Ok(tab)
}

pub(crate) fn activate(
    app: &AppHandle,
    epoch: &str,
    tab: &str,
    viewport: PortalViewport,
    retry: bool,
) -> Result<(), IpcError> {
    validate_tab(app, epoch, tab)?;
    viewport_layout::validate(viewport)?;
    STORE.with_borrow_mut(|state| {
        let changed_tab = state.tabs.active.as_deref() != Some(tab);
        state.tabs.select(tab);
        if changed_tab {
            state.occluded = false;
        }
        let ready = state
            .slots
            .get(tab)
            .is_some_and(|slot| slot.committed.is_some());
        if let Some(view) = state.tabs.tab_mut(tab) {
            if retry && view.status == Status::Error {
                view.status = Status::Booting;
            }
            if ready && view.status == Status::Sleeping {
                view.status = Status::Ready;
            }
        }
        state.viewport = viewport;
    });
    hide_others(app, tab);
    if !guard(app) {
        let errored = STORE.with_borrow(|state| {
            state
                .tabs
                .tab(tab)
                .is_some_and(|t| t.status == Status::Error)
        });
        if retry || !errored {
            if retry && super::url_policy::route_changed(&app.state::<Portal>().config) {
                let others = STORE.with_borrow(|state| {
                    state
                        .slots
                        .keys()
                        .filter(|id| id.as_str() != tab)
                        .cloned()
                        .collect::<Vec<_>>()
                });
                for id in others {
                    close_slot(app, &id, Status::Sleeping, false);
                }
            }
            ensure(app);
            show_active(app, tab)?;
        }
    }
    changed(app);
    Ok(())
}

pub(crate) fn forget(app: &AppHandle, epoch: &str, tab: &str) -> Result<(), IpcError> {
    validate_tab(app, epoch, tab)?;
    close_slot(app, tab, Status::Sleeping, true);
    let next = STORE.with_borrow_mut(|state| {
        let was_active = state.tabs.active.as_deref() == Some(tab);
        state.tabs.forget(tab);
        if !was_active {
            return None;
        }
        state.tabs.active.clone()
    });
    if let Some(next) = next {
        activate(app, epoch, &next, HIDDEN_VIEWPORT, false)?;
    }
    changed(app);
    Ok(())
}

pub(crate) fn suspend_background(app: &AppHandle, epoch: &str) -> Result<u32, IpcError> {
    let ids = STORE.with_borrow(|state| {
        state.tabs.validate(epoch, None)?;
        Ok::<_, IpcError>(
            state
                .slots
                .keys()
                .filter(|id| state.tabs.active.as_ref() != Some(*id))
                .cloned()
                .collect::<Vec<_>>(),
        )
    })?;
    for id in &ids {
        close_slot(app, id, Status::Sleeping, false);
    }
    changed(app);
    Ok(ids.len() as u32)
}

pub(crate) fn leave(app: &AppHandle, epoch: &str) -> Result<(), IpcError> {
    STORE.with_borrow(|state| state.tabs.validate(epoch, None))?;
    sleep(app)
}

pub(crate) fn sleep(app: &AppHandle) -> Result<(), IpcError> {
    release(app, None);
    Ok(())
}
