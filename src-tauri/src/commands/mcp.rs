// 职责：对主 WebView 和主窗口双重核验后，转发本机 MCP 管理操作。
// 输入：六个经 capability 授权的 Tauri 命令及具名契约。
// 输出：脱敏状态、一次性复制内容或批次结果；磁盘操作不阻塞 UI。
use tauri::{Manager, Webview};

use crate::{
    commands::library::run_blocking,
    mcp::McpService,
    models::{IpcError, McpBatchSummary, McpClientConfig, McpConfig, McpStatus},
};

async fn main_only<T: Send + 'static>(
    view: Webview,
    job: impl FnOnce(&McpService) -> Result<T, IpcError> + Send + 'static,
) -> Result<T, IpcError> {
    if view.label() != "main" || view.window().label() != "main" {
        return Err(IpcError::new(
            "mcp_ipc_denied",
            "仅 ClipEX 主窗口可管理 MCP 接入。",
        ));
    }
    let app = view.app_handle().clone();
    run_blocking(app.clone(), move |_| job(app.state::<McpService>().inner())).await
}

#[tauri::command]
pub async fn mcp_get_status(view: Webview) -> Result<McpStatus, IpcError> {
    main_only(view, |service| Ok(service.status())).await
}

#[tauri::command]
pub async fn mcp_save_config(view: Webview, config: McpConfig) -> Result<McpStatus, IpcError> {
    main_only(view, move |service| service.save_config(config)).await
}

#[tauri::command]
pub async fn mcp_rotate_token(view: Webview) -> Result<McpStatus, IpcError> {
    main_only(view, McpService::rotate_token).await
}

#[tauri::command]
pub async fn mcp_copy_client_config(view: Webview) -> Result<McpClientConfig, IpcError> {
    main_only(view, McpService::copy_client_config).await
}

#[tauri::command]
pub async fn mcp_list_batches(view: Webview) -> Result<Vec<McpBatchSummary>, IpcError> {
    main_only(view, McpService::list_batches).await
}

#[tauri::command]
pub async fn mcp_undo_batch(view: Webview, batch_id: String) -> Result<McpBatchSummary, IpcError> {
    main_only(view, move |service| service.undo_batch(batch_id)).await
}
