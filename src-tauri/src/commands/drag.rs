// 职责：start_asset_drag IPC：单会话锁 → 后台线程复验在线路径 → 主 STA UI 线程执行 OLE DoDragDrop。
// 输入：前端提交的 1~200 个素材 UUID、托管 AppState、AppHandle 的主线程调度。
// 输出：DragOutcome（copied/cancelled/none、文件数、是否提权）或结构化 IpcError；校验失败绝不发起系统拖拽。
use std::sync::mpsc;

use tauri::AppHandle;

use super::library::run_blocking;
use crate::drag::{self, DragSession};
use crate::models::{DragOutcome, IpcError};

/// Async command, so it never runs on the UI thread itself: database and filesystem checks run
/// on the blocking pool, and only the modal DoDragDrop is posted to the window's STA thread.
/// The waiting side holds no lock the UI thread needs, so the hand-off cannot deadlock.
#[tauri::command]
pub async fn start_asset_drag(
    app: AppHandle,
    asset_ids: Vec<String>,
) -> Result<DragOutcome, IpcError> {
    let session = DragSession::acquire()?;
    let paths = run_blocking(app.clone(), move |s| {
        drag::prepare_drag(&s.db, &s.data_dir, &asset_ids)
    })
    .await?;
    let file_count = u32::try_from(paths.len()).unwrap_or(u32::MAX);

    let (tx, rx) = mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(drag::run_native_drag(&paths));
    })
    .map_err(|_| IpcError::new("drag_failed", "The UI thread is not available for dragging."))?;
    // If the event loop drops the task without running it, the sender is dropped and recv fails.
    let effect = tauri::async_runtime::spawn_blocking(move || rx.recv())
        .await
        .map_err(|_| IpcError::new("worker_failed", "Background task failed"))?
        .map_err(|_| IpcError::new("drag_failed", "The drag session ended unexpectedly."))??;
    drop(session);

    Ok(DragOutcome {
        effect,
        file_count,
        elevated: drag::is_process_elevated(),
    })
}

#[tauri::command]
pub async fn copy_assets_to_clipboard(
    view: tauri::Webview, app: AppHandle, asset_ids: Vec<String>,
) -> Result<(), IpcError> {
    if view.label() != "main" || view.window().label() != "main" {
        return Err(IpcError::new("forbidden", "仅主窗口允许复制素材文件。"));
    }
    let paths = run_blocking(app.clone(), move |s| drag::prepare_drag(&s.db, &s.data_dir, &asset_ids)).await?;
    let (tx, rx) = mpsc::sync_channel(1);
    app.run_on_main_thread(move || { let _ = tx.send(drag::copy_to_clipboard(&paths)); })
        .map_err(|_| IpcError::new("clipboard_failed", "系统剪贴板不可用。"))?;
    tauri::async_runtime::spawn_blocking(move || rx.recv()).await
        .map_err(|_| IpcError::new("worker_failed", "复制任务失败。"))?
        .map_err(|_| IpcError::new("clipboard_failed", "系统剪贴板不可用。"))?
}
