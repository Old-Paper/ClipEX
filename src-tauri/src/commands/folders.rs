// 职责：向受授权窗口提供文件夹及选中素材的受限变更命令。
// 输入：挂载根 UUID、相对目录、目录名、排序锚点与素材 UUID。
// 输出：后台工作线程上的类型化结果或错误。
use tauri::{AppHandle, Webview};

use super::library::run_blocking;
use crate::{
    folders,
    models::{FolderMutationResult, IpcError, TrashMutationResult},
};

#[tauri::command]
pub async fn create_folder(
    app: AppHandle,
    root_id: String,
    parent_rel_path: String,
    name: String,
) -> Result<FolderMutationResult, IpcError> {
    run_blocking(app, move |s| {
        folders::create_folder(s, &root_id, &parent_rel_path, &name)
    })
    .await
}

#[tauri::command]
pub async fn rename_folder(
    app: AppHandle,
    root_id: String,
    rel_path: String,
    name: String,
) -> Result<FolderMutationResult, IpcError> {
    run_blocking(app, move |s| {
        folders::rename_folder(s, &root_id, &rel_path, &name)
    })
    .await
}

#[tauri::command]
pub async fn move_folder(
    app: AppHandle,
    root_id: String,
    rel_path: String,
    target_parent_rel_path: String,
    before_rel_path: Option<String>,
) -> Result<FolderMutationResult, IpcError> {
    run_blocking(app, move |s| {
        folders::move_folder(
            s,
            &root_id,
            &rel_path,
            &target_parent_rel_path,
            before_rel_path.as_deref(),
        )
    })
    .await
}

#[tauri::command]
pub async fn reorder_folder(
    app: AppHandle,
    root_id: String,
    rel_path: String,
    target_rel_path: String,
    after: bool,
) -> Result<(), IpcError> {
    run_blocking(app, move |s| {
        folders::reorder_folder(s, &root_id, &rel_path, &target_rel_path, after)
    })
    .await
}

#[tauri::command]
pub async fn reveal_folder(
    app: AppHandle,
    root_id: String,
    rel_path: String,
) -> Result<(), IpcError> {
    run_blocking(app, move |s| folders::reveal_folder(s, &root_id, &rel_path)).await
}

#[tauri::command]
pub async fn trash_folder(
    app: AppHandle,
    root_id: String,
    rel_path: String,
) -> Result<TrashMutationResult, IpcError> {
    run_blocking(app, move |s| folders::trash_folder(s, &root_id, &rel_path)).await
}

#[tauri::command]
pub async fn trash_assets(
    app: AppHandle,
    asset_ids: Vec<String>,
) -> Result<TrashMutationResult, IpcError> {
    run_blocking(app, move |s| folders::trash_assets(s, asset_ids)).await
}

#[tauri::command]
pub async fn move_uncategorized_assets(
    view: Webview,
    app: AppHandle,
    root_id: String,
    asset_ids: Vec<String>,
    target_rel_dir: String,
) -> Result<u32, IpcError> {
    if view.label() != "main" || view.window().label() != "main" {
        return Err(IpcError::new("inbox_forbidden", "仅主窗口允许整理未分类。"));
    }
    run_blocking(app, move |s| {
        folders::move_uncategorized_assets(s, &root_id, &asset_ids, &target_rel_dir)
    })
    .await
}

#[tauri::command]
pub async fn move_assets_to_subfolder(
    view: Webview,
    app: AppHandle,
    root_id: String,
    asset_ids: Vec<String>,
    target_rel_dir: String,
) -> Result<u32, IpcError> {
    if view.label() != "main" || view.window().label() != "main" {
        return Err(IpcError::new("forbidden", "仅主窗口允许整理素材。"));
    }
    run_blocking(app, move |s| {
        folders::move_assets_to_subfolder(s, &root_id, &asset_ids, &target_rel_dir)
    })
    .await
}

#[tauri::command]
pub async fn move_assets_recorded(
    view: Webview, app: AppHandle, root_id: String, asset_ids: Vec<String>,
    target_rel_dir: String, inbox_only: bool,
) -> Result<Vec<crate::models::AssetMoveReplay>, IpcError> {
    if view.label() != "main" || view.window().label() != "main" {
        return Err(IpcError::new("forbidden", "仅主窗口允许整理素材。"));
    }
    run_blocking(app, move |s| {
        folders::move_assets_recorded(s, &root_id, &asset_ids, &target_rel_dir, inbox_only)
    }).await
}

#[tauri::command]
pub async fn replay_asset_moves(
    view: Webview, app: AppHandle, root_id: String,
    moves: Vec<crate::models::AssetMoveReplay>, reverse: bool,
) -> Result<(), IpcError> {
    if view.label() != "main" || view.window().label() != "main" {
        return Err(IpcError::new("forbidden", "仅主窗口允许整理素材。"));
    }
    run_blocking(app, move |s| folders::replay_asset_moves(s, &root_id, &moves, reverse)).await
}
