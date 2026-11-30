// 职责：桥接主窗口用户主动触发的 AI IPC，避免 UI 线程磁盘访问。
// 输入：设置更新、素材和库 UUID 或队列操作。
// 输出：脱敏设置、洞察、队列状态和固定错误。
use tauri::{AppHandle, Manager};

use super::library::run_blocking;
use crate::{
    models::{
        AiConfigUpdate, AiConfigView, AiConnectionResult, AiQueueAction, AiQueueView, AssetAi,
        IpcError,
    },
    state::AppState,
};

#[tauri::command]
pub async fn ai_get_config(app: AppHandle) -> Result<AiConfigView, IpcError> {
    run_blocking(app, |s| s.ai.config_view()).await
}

#[tauri::command]
pub async fn ai_save_config(
    app: AppHandle,
    update: AiConfigUpdate,
) -> Result<AiConfigView, IpcError> {
    run_blocking(app, |s| s.ai.save_config(update)).await
}

#[tauri::command]
pub async fn ai_clear_key(app: AppHandle) -> Result<AiConfigView, IpcError> {
    run_blocking(app, |s| s.ai.clear_key()).await
}

#[tauri::command]
pub async fn ai_test_connection(app: AppHandle) -> Result<AiConnectionResult, IpcError> {
    let ai = app.state::<AppState>().ai.clone();
    ai.probe().await
}

#[tauri::command]
pub async fn ai_get_asset(
    app: AppHandle,
    asset_id: String,
    root_id: Option<String>,
) -> Result<Option<AssetAi>, IpcError> {
    run_blocking(app, move |s| s.ai.get_asset(&asset_id, root_id.as_deref())).await
}

#[tauri::command]
pub async fn ai_recognize(
    app: AppHandle,
    asset_id: String,
    root_id: Option<String>,
) -> Result<AiQueueView, IpcError> {
    run_blocking(app, move |s| s.ai.recognize(asset_id, root_id)).await
}

#[tauri::command]
pub async fn ai_clear_asset(
    app: AppHandle,
    asset_id: String,
    root_id: Option<String>,
) -> Result<(), IpcError> {
    run_blocking(app, move |s| {
        s.ai.clear_asset(&asset_id, root_id.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn ai_start_batch(app: AppHandle, root_id: String) -> Result<AiQueueView, IpcError> {
    run_blocking(app, move |s| s.ai.start_batch(root_id)).await
}

#[tauri::command]
pub async fn ai_control_queue(
    app: AppHandle,
    action: AiQueueAction,
) -> Result<AiQueueView, IpcError> {
    run_blocking(app, move |s| s.ai.control(action)).await
}

#[tauri::command]
pub async fn ai_queue_status(app: AppHandle) -> Result<AiQueueView, IpcError> {
    run_blocking(app, |s| Ok(s.ai.queue_view())).await
}
