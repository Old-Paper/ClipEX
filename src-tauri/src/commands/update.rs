// 职责：把主窗口更新命令转发到版本服务或经过校验的浏览器入口。
// 输入：main WebView 的检查模式、更新偏好、版本号或发布地址。
// 输出：更新检查结果及保存后的设置，不暴露通用网络或 Shell 能力。
use tauri::{AppHandle, Manager, Webview};

use crate::{
    commands::library::run_blocking,
    models::IpcError,
    state::AppState,
    update::{now, releases, transport, UpdateCheckResult, UpdateService, UpdateSettingsView},
};

fn require_main(view: &Webview) -> Result<(), IpcError> {
    if view.label() == "main" && view.window().label() == "main" {
        Ok(())
    } else {
        Err(IpcError::new("update_forbidden", "仅主窗口允许检查更新。"))
    }
}

#[tauri::command]
pub async fn get_update_settings(
    view: Webview,
    app: AppHandle,
) -> Result<UpdateSettingsView, IpcError> {
    require_main(&view)?;
    let state = app.state::<AppState>();
    let settings = state.settings.read().unwrap();
    Ok(app.state::<UpdateService>().view(&settings))
}

#[tauri::command]
pub async fn set_update_preferences(
    view: Webview,
    app: AppHandle,
    auto_check_updates: bool,
    include_prerelease_updates: bool,
) -> Result<UpdateSettingsView, IpcError> {
    require_main(&view)?;
    let handle = app.clone();
    run_blocking(app, move |state| {
        handle.state::<UpdateService>().preferences(
            &state.data_dir,
            &state.settings,
            auto_check_updates,
            include_prerelease_updates,
        )
    })
    .await
}

#[tauri::command]
pub async fn ignore_update_version(
    view: Webview,
    app: AppHandle,
    version: String,
) -> Result<UpdateSettingsView, IpcError> {
    require_main(&view)?;
    write_ignore(app, Some(version)).await
}

#[tauri::command]
pub async fn clear_ignored_update_version(
    view: Webview,
    app: AppHandle,
) -> Result<UpdateSettingsView, IpcError> {
    require_main(&view)?;
    write_ignore(app, None).await
}

async fn write_ignore(
    app: AppHandle,
    version: Option<String>,
) -> Result<UpdateSettingsView, IpcError> {
    let handle = app.clone();
    run_blocking(app, move |state| {
        handle
            .state::<UpdateService>()
            .ignore(&state.data_dir, &state.settings, version.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn check_for_updates(
    view: Webview,
    app: AppHandle,
    manual: bool,
) -> Result<UpdateCheckResult, IpcError> {
    require_main(&view)?;
    let state = app.state::<AppState>();
    Ok(app
        .state::<UpdateService>()
        .check(
            &state.data_dir,
            &state.settings,
            manual,
            now,
            transport::fetch,
        )
        .await)
}

#[tauri::command]
pub async fn open_update_release_url(
    view: Webview,
    app: AppHandle,
    url: String,
) -> Result<(), IpcError> {
    require_main(&view)?;
    if app.state::<UpdateService>().isolated {
        return Err(IpcError::new(
            "update_isolated",
            "隔离测试模式下不能打开发布网页。",
        ));
    }
    let url = releases::release_url(&url)
        .ok_or_else(|| IpcError::new("update_url", "仅允许打开 ClipEX 官方发布网页。"))?;
    run_blocking(app, move |_| {
        crate::system_browser::open_validated(&url)
            .map_err(|_| IpcError::new("update_browser", "无法打开系统浏览器。"))
    })
    .await
}
