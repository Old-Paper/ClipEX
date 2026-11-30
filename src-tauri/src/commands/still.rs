// 职责：在主窗口用户请求时解析在线素材并协商高清静帧代理。
// 输入：主窗口及素材 UUID，不接收前端文件路径。
// 输出：通过回环鉴权的 WebP URL，或适合界面显示的错误。
use std::path::PathBuf;

use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;

use crate::{
    cancel::CancelToken,
    media::{still_contract::{canonical_id, is_still, StillError, StillPreview, StillTier}, still_worker, video_probe::SourceStamp},
    models::{AssetCardPage, IpcError},
};

use super::video::VideoState;

#[tauri::command]
pub async fn prepare_still_preview(
    app: AppHandle, window: WebviewWindow, asset_id: String,
) -> Result<StillPreview, IpcError> {
    let id = canonical_id(&asset_id).filter(|_| window.label() == "main")
        .ok_or(StillError::Unavailable)?;
    let video = app.try_state::<VideoState>().ok_or(StillError::Unavailable)?;
    let engine = video.engine.clone();
    let cache = video.cache.clone();
    let (path, source, stamp) = super::library::run_blocking(app, move |state| {
        if state.db.still_card(&asset_id).is_none() {
            return Err(StillError::Unavailable.into());
        }
        let info = state.db.resolve_asset_path(&asset_id, &state.data_dir)
            .map_err(|_| StillError::Unavailable)?;
        let source = PathBuf::from(info.abs_path);
        let stamp = SourceStamp::read(&source).map_err(|_| StillError::Unavailable)?;
        // Deliberately independent of the background scanner's guard lease.
        let path = still_worker::prepare(&cache, id, &source, stamp, StillTier::Display, &CancelToken::new())?;
        Ok((path, source, stamp))
    }).await?;
    let http = engine.still.get().ok_or(StillError::Unavailable)?;
    http.authorize(id, path, source, stamp);
    Ok(engine.still_url(StillTier::Display, id))
}

pub(super) fn decorate_thumbs(video: Option<&VideoState>, page: &mut AssetCardPage) {
    for card in &mut page.items {
        if card.ext.as_deref().is_some_and(is_still) {
            card.thumb_rel_path = card.thumb_rel_path.take().and_then(|relative| {
                if relative.len() != 72 { return None; }
                let asset = Uuid::parse_str(&card.asset_id).ok()?;
                Some(video?.engine.still_url(StillTier::Thumb, asset).url)
            });
        }
    }
}
