// 职责：将 main 窗口的同步 IPC 转发给单飞协调器。
// 输入：脱敏请求、动作与已托管的应用状态。
// 输出：脱敏配置和状态、冲突摘要或稳定的 IpcError。
use tauri::{AppHandle, Manager, State};

use crate::{
    commands::library::run_blocking,
    models::{
        BisyncHealth, BisyncPreparation, IpcError, SyncAction, SyncConfigUpdate, SyncConfigView,
        SyncConflictInfo, SyncMediaConflict, SyncMediaConflictResolution, SyncStatus,
    },
    state::AppState,
};

#[tauri::command]
pub async fn get_sync_config(app: AppHandle) -> Result<SyncConfigView, IpcError> {
    run_blocking(app, |s| s.sync.config()).await
}

#[tauri::command]
pub async fn update_sync_config(
    app: AppHandle,
    config: SyncConfigUpdate,
) -> Result<SyncConfigView, IpcError> {
    run_blocking(app, move |s| s.sync.update_config(config)).await
}

#[tauri::command]
pub async fn get_sync_status(app: AppHandle) -> Result<SyncStatus, IpcError> {
    run_blocking(app, |s| Ok(s.sync.status())).await
}

#[tauri::command]
pub async fn start_google_oauth(app: AppHandle) -> Result<(), IpcError> {
    let engine = app.state::<AppState>().sync.clone();
    engine.connect_google().await
}

#[tauri::command]
pub fn cancel_google_oauth(state: State<'_, AppState>) {
    state.sync.cancel_oauth();
}

#[tauri::command]
pub async fn disconnect_google_account(app: AppHandle) -> Result<(), IpcError> {
    run_blocking(app, |s| s.sync.disconnect_google()).await
}

#[tauri::command]
pub async fn trigger_sync(app: AppHandle, action: SyncAction) -> Result<(), IpcError> {
    run_blocking(app, move |s| s.sync.trigger(action)).await
}

#[tauri::command]
pub fn cancel_sync(state: State<'_, AppState>) {
    state.sync.cancel_sync();
}

#[tauri::command]
pub async fn list_sync_conflicts(app: AppHandle) -> Result<Vec<SyncConflictInfo>, IpcError> {
    run_blocking(app, |s| s.sync.conflicts()).await
}

#[tauri::command]
pub async fn get_bisync_health(app: AppHandle) -> Result<BisyncHealth, IpcError> {
    run_blocking(app, |s| s.sync.bisync_health()).await
}

#[tauri::command]
pub async fn prepare_bisync(
    app: AppHandle,
    action: BisyncPreparation,
    confirmation: String,
) -> Result<(), IpcError> {
    run_blocking(app, move |s| s.sync.prepare_bisync(action, confirmation)).await
}

#[tauri::command]
pub async fn list_sync_media_conflicts(app: AppHandle) -> Result<Vec<SyncMediaConflict>, IpcError> {
    run_blocking(app, |s| s.sync.media_conflicts()).await
}

#[tauri::command]
pub async fn resolve_sync_media_conflict(
    app: AppHandle,
    resolution: SyncMediaConflictResolution,
) -> Result<(), IpcError> {
    let handle = app.clone();
    run_blocking(app, move |s| {
        s.sync.resolve_media_conflict(resolution, &handle)
    })
    .await
}
