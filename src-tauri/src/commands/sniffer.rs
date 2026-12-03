// 职责：只向主窗口提供素材网嗅探与直接下载的窄 IPC 接口。
// 输入：标签、页面代次、资源标识和主窗口目录授权修订。
// 输出：脱敏资源快照、受限图片预览或已归档的素材 ID。
use tauri::{AppHandle, Webview};

use super::portal::require_main;
use crate::{
    models::{
        IpcError, PortalDestination, PortalDirectRequest, PortalTargetAck, SnifferDownloadRequest,
        SnifferPage,
    },
    portal::sniffer,
};

#[tauri::command]
pub fn portal_sniffer_view(
    view: Webview,
    app: AppHandle,
    tab_id: String,
) -> Result<Option<SnifferPage>, IpcError> {
    require_main(&view)?;
    Ok(sniffer::view(&app, &tab_id))
}

#[tauri::command]
pub fn portal_sniffer_clear(
    view: Webview,
    app: AppHandle,
    tab_id: String,
    epoch: String,
) -> Result<(), IpcError> {
    require_main(&view)?;
    sniffer::clear(&app, &tab_id, &epoch)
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
pub async fn portal_direct_download(
    view: Webview,
    app: AppHandle,
    request: PortalDirectRequest,
) -> Result<String, IpcError> {
    require_main(&view)?;
    sniffer::direct(app, request).await
}

#[tauri::command]
pub async fn portal_sniffer_preview(
    view: Webview,
    app: AppHandle,
    tab_id: String,
    epoch: String,
    key: String,
) -> Result<String, IpcError> {
    require_main(&view)?;
    sniffer::preview(app, tab_id, epoch, key).await
}

#[tauri::command]
pub async fn portal_sniffer_quick_target(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
    tab_id: String,
    target: Option<PortalDestination>,
    selection_seq: u32,
) -> Result<PortalTargetAck, IpcError> {
    require_main(&view)?;
    sniffer::quick_target(app, workspace_epoch, tab_id, target, selection_seq).await
}
