// 职责：向受授权窗口提供应用回收站的查询、恢复及确认后清理命令。
// 输入：回收条目 UUID、挂载根 UUID 和清理确认标志。
// 输出：后台工作线程上的类型化结果或错误。
use tauri::AppHandle;

use super::library::run_blocking;
use crate::{
    folders,
    models::{FolderMutationResult, IpcError, TrashEntry, TrashMutationResult},
};

#[tauri::command]
pub async fn list_trash(app: AppHandle) -> Result<Vec<TrashEntry>, IpcError> {
    run_blocking(app, folders::list_trash).await
}

#[tauri::command]
pub async fn restore_trash(
    app: AppHandle,
    root_id: String,
    trash_id: String,
) -> Result<FolderMutationResult, IpcError> {
    run_blocking(app, move |s| folders::restore_trash(s, &root_id, &trash_id)).await
}

#[tauri::command]
pub async fn delete_trash(
    app: AppHandle,
    root_id: String,
    trash_id: String,
    confirmed: bool,
) -> Result<TrashMutationResult, IpcError> {
    run_blocking(app, move |s| {
        folders::delete_trash(s, &root_id, &trash_id, confirmed)
    })
    .await
}

#[tauri::command]
pub async fn clear_trash(app: AppHandle, confirmed: bool) -> Result<TrashMutationResult, IpcError> {
    run_blocking(app, move |s| folders::clear_trash(s, confirmed)).await
}
