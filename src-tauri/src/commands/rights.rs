// 职责：仅允许主窗口读取、保存版权记录及打开已存来源。
// 输入：主窗口、规范素材 UUID 或具名版权编辑请求。
// 输出：版权 DTO 或不回显凭证和 URL 的 IPC 错误；不接收文件路径。
use tauri::{AppHandle, Emitter, EventTarget, WebviewWindow};

use super::library::run_blocking;
use crate::{
    external,
    models::{IpcError, SaveAssetRightsRequest},
    rights_rules::AssetRightsView,
};

fn require_main(window: &WebviewWindow) -> Result<(), IpcError> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(IpcError::new(
            "forbidden",
            "Only the main window can access asset rights.",
        ))
    }
}

#[tauri::command]
pub(crate) async fn get_asset_rights(
    app: AppHandle,
    window: WebviewWindow,
    asset_id: String,
) -> Result<AssetRightsView, IpcError> {
    require_main(&window)?;
    run_blocking(app, move |s| {
        s.db.get_asset_rights(&asset_id).map(AssetRightsView::new)
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_asset_rights(
    app: AppHandle,
    window: WebviewWindow,
    request: SaveAssetRightsRequest,
) -> Result<AssetRightsView, IpcError> {
    require_main(&window)?;
    let asset_id = request.asset_id.clone();
    let rights = run_blocking(app.clone(), move |s| {
        s.db.save_asset_rights(request, &s.device_id)
    })
    .await?;
    let _ = app.emit_to(
        EventTarget::webview_window("main"),
        "asset-rights-updated",
        asset_id,
    );
    Ok(AssetRightsView::new(Some(rights)))
}

#[tauri::command]
pub(crate) async fn open_asset_source_url(
    app: AppHandle,
    window: WebviewWindow,
    asset_id: String,
) -> Result<(), IpcError> {
    require_main(&window)?;
    run_blocking(app, move |s| {
        external::open_asset_source_url(&s.db, &asset_id)
    })
    .await
}
