// 职责：维护单槽启动截止时间、资源避让与主窗口状态快照。
// 输入：主线程状态变化、WebView2 异常、应用监测时钟。
// 输出：状态推送和安全释放后的后续启动机会。
use super::*;
use crate::{
    models::{PortalChange, PortalWorkspaceView},
    portal::notify,
    state::AppState,
};
use std::time::Duration;

const HIDDEN_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn changed(app: &AppHandle) {
    notify(app, PortalChange::default());
}

pub(super) fn transition(app: &AppHandle, status: Status) {
    let update = SLOT.with_borrow_mut(|slot| {
        let update = slot.status != status;
        slot.status = status;
        slot.diagnostic = None;
        slot.guard_process = None;
        update
    });
    if update {
        changed(app);
    }
}

pub(super) fn reset(
    app: &AppHandle,
    status: Status,
    diagnostic: Option<PortalDiagnostic>,
    guard_process: Option<String>,
    keep_selection: bool,
) {
    let (native, update) = SLOT.with_borrow_mut(|slot| {
        let update = slot.status != status
            || diagnostic.is_some()
            || slot.guard_process != guard_process
            || !keep_selection && slot.selected.is_some();
        slot.boot.invalidate();
        if !keep_selection {
            slot.selected = None;
        }
        slot.committed_site = None;
        slot.navigation = None;
        slot.hidden = None;
        slot.status = status;
        slot.diagnostic = diagnostic;
        slot.guard_process = guard_process;
        (slot.native.take(), update)
    });
    super::super::sniffer::invalidate(app, !keep_selection);
    webview_win::cancel_startup();
    if let Some(native) = native {
        native.shutdown(app);
    }
    if update {
        changed(app);
    }
}

pub(super) fn fail(app: &AppHandle, diagnostic: PortalDiagnostic) {
    diagnostics::warning(&diagnostic);
    reset(app, Status::Error, Some(diagnostic), None, true);
}

pub(super) fn guard(app: &AppHandle) -> bool {
    let config = &app.state::<Portal>().config;
    let simulated = config
        .smoke_guard_flag
        .as_ref()
        .is_some_and(|path| path.is_file());
    let guard = app.state::<AppState>().guard.status();
    if !simulated && !guard.editor_active {
        return false;
    }
    let editor = if simulated {
        Some("Adobe Premiere Pro.exe".into())
    } else {
        guard.active_editor_name
    };
    reset(app, Status::GuardPaused, None, editor, true);
    true
}

pub(super) fn start(app: &AppHandle) -> Result<(), PortalDiagnostic> {
    let Some(generation) = SLOT.with_borrow_mut(|slot| slot.boot.begin(Instant::now())) else {
        return Ok(());
    };
    transition(app, Status::Booting);
    let (parent, _) = window_geometry(app)?;
    let main = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(crate::portal::boot_gate::BOOT_TIMEOUT).await;
        let _ = crate::portal::on_ui(&main, move |app| timeout(app, Some(generation))).await;
    });
    webview_win::create(
        parent,
        webview_win::Context {
            app: app.clone(),
            config: app.state::<Portal>().config.clone(),
            generation,
        },
    )
}

fn timeout(app: &AppHandle, expected: Option<u64>) {
    let expired = SLOT.with_borrow_mut(|slot| {
        expected.is_none_or(|generation| generation == slot.boot.generation)
            && slot.boot.expire(Instant::now())
    });
    if expired {
        fail(
            app,
            diagnostics::issue(
                "environment_or_controller_create",
                "webview2_boot_timeout",
                "WebView2 启动超过 15 秒。请重试或检查 WebView2 Runtime。",
            ),
        );
    }
}

pub(crate) fn snapshot(_app: &AppHandle) -> PortalWorkspaceView {
    SLOT.with_borrow(|slot| PortalWorkspaceView {
        tabs: slot.tabs.values().cloned().collect(),
        status: slot.status,
        sleeping: matches!(slot.status, Status::Sleeping | Status::GuardPaused),
        active_site_id: slot.selected.as_ref().map(|s| s.site.id.clone()),
        diagnostic: slot.diagnostic.clone(),
        guard_process: slot.guard_process.clone(),
        ..Default::default()
    })
}

pub(crate) fn monitor_needed() -> bool {
    SLOT.with_borrow(|slot| {
        slot.selected.is_some()
            && matches!(
                slot.status,
                Status::Booting | Status::Ready | Status::Sleeping
            )
    })
}

fn hidden_timeout_elapsed(hidden: Option<Instant>, now: Instant, has_downloads: bool) -> bool {
    !has_downloads && hidden.is_some_and(|since| now.duration_since(since) >= HIDDEN_TIMEOUT)
}

pub(crate) fn tick(app: &AppHandle) {
    if !monitor_needed() || guard(app) {
        return;
    }
    let expired = SLOT.with_borrow(|slot| {
        hidden_timeout_elapsed(
            slot.hidden,
            Instant::now(),
            slot.native
                .as_ref()
                .is_some_and(|view| view.has_pending_downloads()),
        )
    });
    if expired {
        let _ = sleep(app);
    } else {
        timeout(app, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_portal_expires_at_fifteen_seconds_unless_downloading() {
        let hidden = Instant::now();
        let before = hidden + Duration::from_millis(14_999);
        let deadline = hidden + Duration::from_secs(15);
        assert!(!hidden_timeout_elapsed(Some(hidden), before, false));
        assert!(hidden_timeout_elapsed(Some(hidden), deadline, false));
        assert!(!hidden_timeout_elapsed(None, deadline, false));

        let after = deadline + Duration::from_secs(1);
        assert!(!hidden_timeout_elapsed(Some(hidden), after, true));
        assert!(hidden_timeout_elapsed(Some(hidden), after, false));
    }
}
