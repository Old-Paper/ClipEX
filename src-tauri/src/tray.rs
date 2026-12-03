// 职责：保留托盘控制面，管理 main 窗口销毁/重建与完全退出。
// 输入：Tauri 窗口、托盘事件及 AppState 中的关窗设置。
// 输出：原配置重建的 WebView2 窗口，或释放守护及 Sidecar 后的退出。
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent, WebviewWindowBuilder, Window, WindowEvent,
};

use crate::state::AppState;

const SHOW: &str = "show-clipex";
const QUIT: &str = "quit-clipex";
const PAUSE_MEDIA: &str = "pause-media-enrichment";
const TRAY: &str = "clipex-tray";
const MAIN: &str = "main";

#[derive(Default)]
struct Lifecycle {
    is_quitting: AtomicBool,
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    app.manage(Lifecycle::default());
    let show = MenuItem::with_id(app, SHOW, "显示 ClipEX", true, None::<&str>)?;
    let status = MenuItem::with_id(app, "status", "ClipEX · 资源守护中", false, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, "完全退出", true, None::<&str>)?;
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

fn quitting(app: &AppHandle) -> bool {
    app.try_state::<Lifecycle>()
        .is_some_and(|state| state.is_quitting.load(Ordering::Acquire))
}

pub(super) fn show_window(app: &AppHandle) {
    if quitting(app) {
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
        WebviewWindowBuilder::from_config(app, config)?.build()?
    };
    window.show()?;
    app.state::<AppState>().enrichment.set_tray_paused(false);
    window.unminimize()?;
    window.set_focus()
}

fn stop(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.enrichment.stop();
        state.sync.stop();
        state.guard.stop();
    }
    if let Some(live) = app.try_state::<crate::media::live_queue::LiveMedia>() {
        live.stop();
    }
}

fn quit_app(app: &AppHandle) {
    if app
        .state::<Lifecycle>()
        .is_quitting
        .swap(true, Ordering::AcqRel)
    {
        return;
    }
    stop(app);
    app.exit(0);
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN || !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    let app = window.app_handle();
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
        RunEvent::ExitRequested { api, .. } if !quitting(app) => api.prevent_exit(),
        RunEvent::Exit => stop(app),
        _ => {}
    }
}
