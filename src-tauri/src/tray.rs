// 职责：管理托盘、main 窗口销毁/重建与进程生命周期。
// 输入：Tauri 窗口、托盘、主界面 IPC 和 AppState 中的关窗设置。
// 输出：原配置重建的 WebView2 窗口，或清理资源后的退出/重启。
use std::{path::PathBuf, sync::Mutex};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent, Webview, WebviewWindowBuilder, Window, WindowEvent,
};

use crate::{models::IpcError, state::AppState};

const SHOW: &str = "show-clipex";
const QUIT: &str = "quit-clipex";
const PAUSE_MEDIA: &str = "pause-media-enrichment";
const TRAY: &str = "clipex-tray";
const MAIN: &str = "main";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shutdown {
    Quit,
    Restart,
}

#[derive(Default)]
struct Lifecycle {
    pending: Mutex<Option<Shutdown>>,
    webview_dir: Option<PathBuf>,
}

impl Lifecycle {
    fn begin(&self, action: Shutdown) -> bool {
        let mut pending = self.pending.lock().unwrap();
        if pending.is_some() {
            return false;
        }
        *pending = Some(action);
        true
    }

    fn pending(&self) -> Option<Shutdown> {
        *self.pending.lock().unwrap()
    }
}

pub fn init(app: &AppHandle, webview_dir: Option<PathBuf>) -> tauri::Result<()> {
    app.manage(Lifecycle {
        webview_dir,
        ..Lifecycle::default()
    });
    let show = MenuItem::with_id(app, SHOW, "显示 ClipEX", true, None::<&str>)?;
    let status = MenuItem::with_id(app, "status", "ClipEX · 资源守护中", false, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, "彻底退出 ClipEX", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, PAUSE_MEDIA, "暂停后台媒体补齐", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &status, &pause, &quit])?;
    let mut builder = TrayIconBuilder::with_id(TRAY)
        .menu(&menu)
        .tooltip("ClipEX · 资源守护中")
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            SHOW => show_window(app),
            PAUSE_MEDIA => {
                let paused = app.state::<AppState>().enrichment.toggle_paused();
                let _ = pause.set_text(if paused {
                    "恢复后台媒体补齐"
                } else {
                    "暂停后台媒体补齐"
                });
            }
            QUIT => quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|icon, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                show_window(icon.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn pending_shutdown(app: &AppHandle) -> Option<Shutdown> {
    app.try_state::<Lifecycle>()
        .and_then(|state| state.pending())
}

pub(super) fn show_window(app: &AppHandle) {
    if pending_shutdown(app).is_some() {
        return;
    }
    if let Err(err) = restore_window(app) {
        eprintln!("warning: ClipEX could not restore its window: {err}");
    }
}

fn restore_window(app: &AppHandle) -> tauri::Result<()> {
    let window = if let Some(window) = app.get_webview_window(MAIN) {
        window
    } else {
        let config = app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == MAIN)
            .ok_or_else(|| tauri::Error::WindowNotFound)?;
        let mut builder = WebviewWindowBuilder::from_config(app, config)?;
        if let Some(directory) = &app.state::<Lifecycle>().webview_dir {
            builder = builder.data_directory(directory.clone());
        }
        let tier = app.state::<AppState>().settings.read().unwrap().memory_tier;
        builder =
            builder.additional_browser_args(&crate::guard::webview_memory::main_browser_args(tier));
        builder.build()?
    };
    window.show()?;
    crate::guard::webview_memory::reset_normal(&window);
    app.state::<AppState>().enrichment.set_tray_paused(false);
    window.unminimize()?;
    window.set_focus()
}

fn stop(app: &AppHandle) {
    crate::portal::close(app);
    if let Some(video) = app.try_state::<crate::commands::video::VideoState>() {
        video.clear();
    }
    if let Some(service) = app.try_state::<crate::mcp::McpService>() {
        service.shutdown();
    }
    if let Some(state) = app.try_state::<AppState>() {
        state.ai.cancel_all();
        state.enrichment.stop();
        state.sync.stop();
        state.guard.stop();
    }
    if let Some(live) = app.try_state::<crate::media::live_queue::LiveMedia>() {
        live.stop();
    }
}

fn request_shutdown(app: &AppHandle, action: Shutdown) {
    if !app.state::<Lifecycle>().begin(action) {
        return;
    }
    match action {
        Shutdown::Quit => app.exit(0),
        // `restart()` on Tauri's main thread skips RunEvent::Exit.
        Shutdown::Restart => app.request_restart(),
    }
}

fn quit_app(app: &AppHandle) {
    request_shutdown(app, Shutdown::Quit);
}

fn request_main_shutdown(view: &Webview, action: Shutdown) -> Result<(), IpcError> {
    // The capability checks origin and webview; a child in the main window is not the UI.
    if view.label() != MAIN || view.window().label() != MAIN {
        return Err(IpcError::new("forbidden", "仅主窗口可重启或退出 ClipEX。"));
    }
    request_shutdown(view.app_handle(), action);
    Ok(())
}

#[tauri::command]
pub(super) fn restart_clipex(view: Webview) -> Result<(), IpcError> {
    request_main_shutdown(&view, Shutdown::Restart)
}

#[tauri::command]
pub(super) fn quit_clipex(view: Webview) -> Result<(), IpcError> {
    request_main_shutdown(&view, Shutdown::Quit)
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN || !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    let app = window.app_handle();
    if pending_shutdown(app).is_some() {
        return;
    }
    if !app
        .state::<AppState>()
        .settings
        .read()
        .unwrap()
        .close_to_tray
    {
        quit_app(app);
    } else {
        app.state::<AppState>().enrichment.set_tray_paused(true);
    }
    // No prevent_close: tao destroys the window and the associated WebView controller.
}

pub fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        RunEvent::ExitRequested { api, code, .. }
            if !matches!(
                (pending_shutdown(app), code),
                (Some(Shutdown::Quit), Some(0))
                    | (Some(Shutdown::Restart), Some(tauri::RESTART_EXIT_CODE))
            ) =>
        {
            // Destroying the last window is not a request to stop the process.
            api.prevent_exit();
        }
        RunEvent::Exit => {
            stop(app);
            let restarting = pending_shutdown(app) == Some(Shutdown::Restart);
            crate::single_instance::stop(app, restarting);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_shutdown_request_wins() {
        for (first, second) in [
            (Shutdown::Quit, Shutdown::Restart),
            (Shutdown::Restart, Shutdown::Quit),
        ] {
            let lifecycle = Lifecycle::default();
            assert!(lifecycle.pending().is_none());
            assert!(lifecycle.begin(first));
            assert!(!lifecycle.begin(first));
            assert!(!lifecycle.begin(second));
            assert!(lifecycle.pending() == Some(first));
        }
    }
}
