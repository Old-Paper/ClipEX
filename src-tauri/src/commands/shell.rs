// 职责：STEP 04 前端所需的窄 IPC：缓存根路径、原生选目录、系统默认打开。
// 输入：托管 AppState、发起调用的主窗口与素材 UUID。
// 输出：RuntimePaths / 选中目录 / 打开结果；不向前端开放 dialog 插件命令或 asset scope。
use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use super::library::run_blocking;
use crate::models::{IpcError, RuntimePaths};
use crate::state::AppState;

/// Only the thumbnail cache root is disclosed; it is already covered by the static scope.
#[tauri::command]
pub fn runtime_paths(state: State<'_, AppState>) -> Result<RuntimePaths, IpcError> {
    let thumbs = state.data_dir.join("thumbs");
    let thumbs_root_dir = thumbs
        .to_str()
        .ok_or_else(|| IpcError::new("invalid_path", "The cache path is not valid Unicode."))?
        .to_owned();
    Ok(RuntimePaths { thumbs_root_dir })
}

/// The picker runs in Rust so the plugin's JS `open` command — which widens the asset scope
/// recursively for any chosen folder — never has to be granted. The returned path still has to
/// pass `add_root` validation before anything becomes readable.
#[tauri::command]
pub async fn pick_root_folder(window: WebviewWindow) -> Result<Option<String>, IpcError> {
    let task = tauri::async_runtime::spawn_blocking(move || {
        window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("选择要挂载的素材文件夹")
            .blocking_pick_folder()
    });
    let picked = task
        .await
        .map_err(|_| IpcError::new("worker_failed", "Background task failed"))?;
    match picked {
        None => Ok(None),
        Some(path) => {
            let path = path
                .into_path()
                .map_err(|_| IpcError::new("invalid_path", "The selected folder is unsupported."))?;
            path.to_str()
                .map(|text| Some(text.to_owned()))
                .ok_or_else(|| IpcError::new("invalid_path", "The folder path is not valid Unicode."))
        }
    }
}

#[tauri::command]
pub async fn open_asset_external(app: AppHandle, asset_id: String) -> Result<(), IpcError> {
    run_blocking(app, move |s| {
        crate::external::open_asset_external(&s.db, &s.data_dir, &asset_id)
    })
    .await
}
