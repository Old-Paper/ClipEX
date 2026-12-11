// 职责：将阶段 2 IPC 参数交给纯 Rust 素材元数据服务。
// 输入：主窗口请求、应用状态与设备身份。
// 输出：后台线程完成的具名 DTO、改动数或 IpcError。
use tauri::AppHandle;

use super::library::run_blocking;
use crate::models::{AssetDetail, IpcError, NoteWriteResult, TagSummary};

#[tauri::command]
pub async fn get_asset_detail(app: AppHandle, asset_id: String) -> Result<AssetDetail, IpcError> {
    run_blocking(app, move |s| s.db.get_asset_detail(&asset_id)).await
}

#[tauri::command]
pub async fn upsert_note(
    app: AppHandle,
    asset_id: String,
    body: String,
    expected_updated_at: Option<i64>,
) -> Result<NoteWriteResult, IpcError> {
    run_blocking(app, move |s| {
        s.db.upsert_note(&asset_id, body, expected_updated_at, &s.device_id)
    })
    .await
}

#[tauri::command]
pub async fn edit_assets_recorded(
    app: AppHandle,
    asset_ids: Vec<String>,
    change: crate::models::AssetEdit,
) -> Result<Vec<crate::models::AssetEditReceipt>, IpcError> {
    run_blocking(app, move |s| {
        s.db.edit_assets_recorded(asset_ids, change, &s.device_id)
    })
    .await
}

#[tauri::command]
pub async fn set_asset_copyright_statuses(
    app: AppHandle,
    request: crate::models::SetAssetCopyrightStatusesRequest,
) -> Result<(), IpcError> {
    run_blocking(app, move |s| s.db.set_asset_copyright_statuses(request, &s.device_id)).await
}

#[tauri::command]
pub async fn replay_asset_edits(
    app: AppHandle,
    receipts: Vec<crate::models::AssetEditReceipt>,
    reverse: bool,
) -> Result<(), IpcError> {
    run_blocking(app, move |s| {
        s.db.replay_asset_edits(receipts, reverse, &s.device_id)
    })
    .await
}

#[tauri::command]
pub async fn list_tags(
    app: AppHandle,
    root_id: Option<String>,
) -> Result<Vec<TagSummary>, IpcError> {
    run_blocking(app, move |s| s.db.list_tags_scoped(root_id.as_deref())).await
}

#[tauri::command]
pub async fn backfill_missing_colors(app: AppHandle, limit: Option<u32>) -> Result<u32, IpcError> {
    run_blocking(app, move |s| {
        let work = s.guard.begin_work()?;
        s.backfill_missing_colors(limit, &work.cancel)
    })
    .await
}
