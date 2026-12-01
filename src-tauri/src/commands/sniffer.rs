// 职责：只向主窗口提供素材网嗅探的窄 IPC 接口。
// 输入：页面代次、资源标识或由主窗口选中的当前目录。
// 输出：脱敏资源快照、受限图片预览或已归档的素材 ID。
use tauri::{AppHandle, Webview};

use super::portal::require_main;
use crate::{
    models::{IpcError, PortalDestination, SnifferDownloadRequest, SnifferPage},
    portal::sniffer,
};

#[tauri::command]
pub fn portal_sniffer_view(view: Webview, app: AppHandle) -> Result<Option<SnifferPage>, IpcError> {
    require_main(&view)?;
    Ok(sniffer::view(&app))
}

#[tauri::command]
pub fn portal_sniffer_clear(view: Webview, app: AppHandle, epoch: String) -> Result<(), IpcError> {
    require_main(&view)?;
    sniffer::clear(&app, &epoch)
}

#[tauri::command]
pub async fn portal_sniffer_download(
    view: Webview,
    app: AppHandle,
    request: SnifferDownloadRequest,
) -> Result<String, IpcError> {
    require_main(&view)?;
    sniffer::download(app, request).await
}

#[tauri::command]
pub async fn portal_sniffer_preview(
    view: Webview,
    app: AppHandle,
    epoch: String,
    key: String,
) -> Result<String, IpcError> {
    require_main(&view)?;
    sniffer::preview(app, epoch, key).await
}

#[tauri::command]
pub fn portal_sniffer_quick_target(
    view: Webview,
    app: AppHandle,
    target: Option<PortalDestination>,
) -> Result<(), IpcError> {
    require_main(&view)?;
    sniffer::quick_target(&app, target)
}
