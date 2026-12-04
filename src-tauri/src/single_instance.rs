// 职责：在应用状态打开前仲裁主实例，并在重启时释放本实例锁。
// 输入：已校验的冒烟隔离路径及 Tauri 的本地数据目录。
// 输出：保留主实例锁和唤醒监听，或通知已有实例后正常退出。
#[cfg(windows)]
mod windows;

use crate::media_smoke::Isolation;

#[cfg(any(windows, test))]
fn lock_directory(
    isolation: Option<&Isolation>,
    resolve: impl FnOnce() -> tauri::Result<std::path::PathBuf>,
) -> Option<tauri::Result<std::path::PathBuf>> {
    match isolation {
        Some(paths) if paths.network.is_some() => Some(Ok(paths.data.clone())),
        Some(_) => None,
        None => Some(resolve()),
    }
}

pub(super) fn init(
    app: &tauri::App,
    isolation: Option<&Isolation>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    {
        use tauri::Manager;

        let Some(directory) = lock_directory(isolation, || app.path().app_local_data_dir()) else {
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
        app.manage(std::sync::Mutex::new(Some(primary)));
    }
    #[cfg(not(windows))]
    let _ = (app, isolation);
    Ok(())
}

pub(super) fn stop(app: &tauri::AppHandle, restarting: bool) {
    #[cfg(windows)]
    {
        use tauri::Manager;
        if let Some(primary) = app.try_state::<std::sync::Mutex<Option<windows::Primary>>>() {
            let mut primary = primary.lock().unwrap();
            if restarting {
                // Drop joins the listener and closes the mutex before Tauri spawns the next process.
                drop(primary.take());
            } else if let Some(primary) = primary.as_mut() {
                // Keep the mutex through normal process exit.
                primary.stop_listening();
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (app, restarting);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_does_not_resolve_the_regular_lock() {
        let temp = tempfile::tempdir().unwrap();
        let mut isolated = Isolation {
            network: None,
            data: temp.path().join("data"),
            webview: temp.path().join("webview"),
        };
        let regular = || panic!("resolved normal directory");
        assert!(lock_directory(Some(&isolated), regular).is_none());

        isolated.network = Some(Vec::new());
        let path = lock_directory(Some(&isolated), regular).unwrap().unwrap();
        assert_eq!(path, isolated.data);

        let path = lock_directory(None, || Ok(temp.path().join("regular")))
            .unwrap()
            .unwrap();
        assert_eq!(path, temp.path().join("regular"));
    }
}
