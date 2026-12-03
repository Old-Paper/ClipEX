// 职责：将阶段 1 IPC 转发到索引服务，挂载/扫描成功后联动 asset scope 放行。
// 输入：已授权窗口提交的根路径、UUID 或卡片查询参数。
// 输出：异步调用结果；磁盘与数据库访问均不阻塞 UI 线程。
use std::{future::Future, path::Path};

use tauri::{AppHandle, Manager, WebviewWindow};

use crate::{
    asset_scope::allow_root,
    folders::{order_sync::mount_root_locked, serialized},
    models::{
        AssetCardPage, AssetCardQuery, AssetPathInfo, FolderNode, IpcError, RootInfo, ScanSummary,
    },
    state::AppState,
};

pub(crate) fn run_blocking<T: Send + 'static>(
    app: AppHandle,
    job: impl FnOnce(&AppState) -> Result<T, IpcError> + Send + 'static,
) -> impl Future<Output = Result<T, IpcError>> {
    let task = tauri::async_runtime::spawn_blocking(move || job(app.state::<AppState>().inner()));
    async move {
        task.await
            .map_err(|_| IpcError::new("worker_failed", "Background task failed"))?
    }
}

/// Validation (private dirs, reparse points, overlap) and the INSERT happen first; the asset
/// scope is widened only for the committed, re-validated root.
#[tauri::command]
pub async fn add_root(app: AppHandle, path: String) -> Result<RootInfo, IpcError> {
    let scope = app.asset_protocol_scope();
    let handle = app.clone();
    run_blocking(app, move |s| {
        let result = serialized(s, || {
            let info = mount_root_locked(s, Path::new(&path))?;
            allow_root(&s.db, &s.data_dir, &info.root_id, &scope)?;
            Ok(info)
        });
        crate::media::live_queue::refresh_watches(&handle);
        result
    })
    .await
}

#[tauri::command]
pub async fn remove_root(
    app: AppHandle,
    window: WebviewWindow,
    root_id: String,
) -> Result<(), IpcError> {
    if window.label() != "main" {
        return Err(IpcError::new("forbidden", "只允许在主窗口取消挂载。"));
    }
    let scope = app.asset_protocol_scope();
    let handle = app.clone();
    run_blocking(app, move |s| {
        let result = crate::folders::remove_root(s, &root_id, |path| {
            scope
                .forbid_directory(path, true)
                .map_err(|err| IpcError::new("scope_failed", err.to_string()))
        });
        crate::media::live_queue::refresh_watches(&handle);
        result
    })
    .await
}

#[tauri::command]
pub async fn list_roots(app: AppHandle) -> Result<Vec<RootInfo>, IpcError> {
    run_blocking(app, |s| s.db.list_roots()).await
}

#[tauri::command]
pub async fn list_folders(
    app: AppHandle,
    root_id: Option<String>,
) -> Result<Vec<FolderNode>, IpcError> {
    run_blocking(app, move |s| crate::folders::list_folders(s, root_id)).await
}

#[tauri::command]
pub async fn scan_root(
    app: AppHandle,
    root_id: String,
    force_rehash: bool,
) -> Result<ScanSummary, IpcError> {
    let scope = app.asset_protocol_scope();
    let handle = app.clone();
    run_blocking(app, move |s| {
        let cancel = crate::cancel::CancelToken::new();
        let summary = crate::billfish::scan_and_notify(s, &root_id, force_rehash, &cancel)?;
        // Best effort: a root that was offline at startup becomes previewable after a
        // successful scan. Failure leaves the scope unchanged and does not void the scan.
        let _ = serialized(s, || allow_root(&s.db, &s.data_dir, &root_id, &scope));
        crate::media::live_queue::refresh_watches(&handle);
        Ok(summary)
    })
    .await
}

#[tauri::command]
pub async fn list_asset_cards(
    app: AppHandle,
    query: AssetCardQuery,
) -> Result<AssetCardPage, IpcError> {
    let mut page = run_blocking(app.clone(), move |s| s.db.list_asset_cards(query)).await?;
    let video = app.try_state::<super::video::VideoState>();
    super::still::decorate_thumbs(video.as_deref(), &mut page);
    Ok(page)
}

#[tauri::command]
pub async fn get_preview_path(
    app: AppHandle,
    asset_id: String,
) -> Result<Option<String>, IpcError> {
    run_blocking(app, move |s| s.db.get_preview_path(&asset_id, &s.data_dir)).await
}

#[tauri::command]
pub async fn resolve_asset_path(
    app: AppHandle,
    asset_id: String,
) -> Result<AssetPathInfo, IpcError> {
    run_blocking(app, move |s| {
        s.db.resolve_asset_path(&asset_id, &s.data_dir)
    })
    .await
}

#[tauri::command]
pub async fn rename_asset(
    app: AppHandle,
    window: WebviewWindow,
    asset_id: String,
    expected_name: String,
    new_stem: String,
) -> Result<String, IpcError> {
    if window.label() != "main" {
        return Err(IpcError::new("forbidden", "只允许在主窗口重命名素材。"));
    }
    run_blocking(app, move |s| {
        crate::folders::rename_asset(s, &asset_id, &expected_name, &new_stem)
    })
    .await
}

#[tauri::command]
pub async fn list_subfolder_covers(
    app: AppHandle,
    root_id: String,
    folder_rel: Option<String>,
) -> Result<Vec<crate::models::SubfolderCover>, IpcError> {
    run_blocking(app, move |s| crate::folders::list_subfolder_covers(s, root_id, folder_rel)).await
}
