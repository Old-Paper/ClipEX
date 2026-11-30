// 职责：在应用状态打开前仲裁主实例；冒烟使用独立的启动路径。
// 输入：已校验的冒烟隔离状态及 Tauri 的本地数据目录。
// 输出：保留主实例锁和唤醒监听，或通知已有实例后正常退出。
#[cfg(windows)]
mod windows;

#[cfg(any(windows, test))]
fn lock_directory<T>(isolated: bool, resolve: impl FnOnce() -> T) -> Option<T> {
    if isolated {
        None
    } else {
        Some(resolve())
    }
}

pub(super) fn init(app: &tauri::App, isolated: bool) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    {
        use tauri::Manager;

        let Some(directory) = lock_directory(isolated, || app.path().app_local_data_dir()) else {
            return Ok(());
        };
        let handle = app.handle().clone();
        let Some(primary) = windows::Primary::claim(&directory?, move || {
            let app = handle.clone();
            let _ = handle.run_on_main_thread(move || crate::tray::show_window(&app));
        })?
        else {
            // Do not start a second event loop, WebView, database or background service.
            std::process::exit(0);
        };
        app.manage(std::sync::Mutex::new(primary));
    }
    #[cfg(not(windows))]
    let _ = (app, isolated);
    Ok(())
}

pub(super) fn stop(app: &tauri::AppHandle) {
    #[cfg(windows)]
    {
        use tauri::Manager;
        if let Some(primary) = app.try_state::<std::sync::Mutex<windows::Primary>>() {
            primary.lock().unwrap().stop_listening();
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::lock_directory;

    #[test]
    fn isolated_media_smoke_does_not_resolve_or_claim_the_regular_lock() {
        assert_eq!(
            lock_directory(true, || panic!("resolved normal directory")),
            None::<()>
        );
        assert_eq!(lock_directory(false, || "regular"), Some("regular"));
    }
}
