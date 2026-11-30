// 职责：由主窗口按需查询在线素材规格。
// 输入：主窗口、素材 UUID 及应用状态，不接收文件路径。
// 输出：只读、可缓存的素材规格，或不含原件路径的 IPC 错误。
use tauri::{AppHandle, Manager, WebviewWindow};

use super::video::VideoState;
use crate::{
    media::specs,
    models::{AssetMediaSpecs, IpcError},
};

#[tauri::command]
pub(crate) async fn get_asset_media_specs(
    app: AppHandle,
    window: WebviewWindow,
    asset_id: String,
) -> Result<AssetMediaSpecs, IpcError> {
    if window.label() != "main" {
        return Err(specs::unavailable());
    }
    let cache = app
        .try_state::<VideoState>()
        .ok_or_else(specs::unavailable)?
        .cache
        .clone();
    super::library::run_blocking(app, move |s| {
        specs::get_asset_media_specs(
            &s.db,
            &s.data_dir,
            &cache,
            s.sidecar_dir.as_deref(),
            &asset_id,
        )
    })
    .await
}
