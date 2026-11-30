// 职责：连接主窗口的视频协商 IPC 与本地回环播放引擎。
// 输入：素材 UUID、播放模式、时间和代数，以及后端维护的 SQLite 索引。
// 输出：当代播放会话或不含路径和进程细节的错误。
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;

use crate::{
    cancel::CancelToken,
    media::{
        probe::MediaTools,
        proxy_cache::ProxyCache,
        stream_server::PreviewEngine,
        video_contract::{VideoPreviewRequest, VideoPreviewSession},
        video_error::{
            inspect_source, missing, source_io, superseded, transcode_failed, unavailable,
        },
    },
    models::{IpcError, MediaType},
    state::AppState,
};

pub(crate) struct VideoState {
    pub(super) engine: Arc<PreviewEngine>,
    pub(super) cache: Arc<ProxyCache>,
}

impl VideoState {
    pub(crate) fn open(state: &AppState) -> std::io::Result<Self> {
        let cache = Arc::new(ProxyCache::new(&state.data_dir)?);
        let ffmpeg = MediaTools::discover_ffmpeg(state.sidecar_dir.as_deref(), &CancelToken::new());
        let db = state.db.clone();
        let data = state.data_dir.clone();
        let resolve = Arc::new(move |id: Uuid| resolve(&db, &data, id).ok());
        let engine =
            tauri::async_runtime::block_on(PreviewEngine::start(ffmpeg, cache.clone(), resolve))?;
        let _ = engine
            .still
            .set(Arc::new(crate::media::still_http::StillHttp::new(
                state.db.clone(),
                cache.clone(),
                state.data_dir.clone(),
            )));
        Ok(Self { engine, cache })
    }

    pub(crate) fn clear(&self) {
        self.engine.clear();
    }
}

fn resolve(db: &crate::db::AppDb, data: &Path, id: Uuid) -> Result<PathBuf, IpcError> {
    let info = db
        .resolve_asset_path(&id.to_string(), data)
        .map_err(|error| {
            eprintln!("video preview resolve {id}: {error}");
            match error.code.as_str() {
                "asset_not_found" | "path_not_found" => missing(),
                _ => unavailable(),
            }
        })?;
    let path = PathBuf::from(info.abs_path);
    let is_m4a = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("m4a"));
    if info.card.media_type == Some(MediaType::Video)
        || (info.card.media_type == Some(MediaType::Audio) && is_m4a)
    {
        Ok(path)
    } else {
        Err(invalid_request())
    }
}

#[tauri::command]
pub async fn begin_video_preview(
    app: AppHandle,
    window: WebviewWindow,
    request: VideoPreviewRequest,
) -> Result<VideoPreviewSession, IpcError> {
    authorize_main(&window, request.epoch)?;
    let id = Uuid::parse_str(&request.asset_id).map_err(|_| invalid_request())?;
    if id.is_nil()
        || id.to_string() != request.asset_id
        || !request.start_sec.is_finite()
        || request.start_sec < 0.0
    {
        return Err(invalid_request());
    }
    let video = app.try_state::<VideoState>().ok_or_else(unavailable)?;
    let engine = video.engine.clone();
    let cache = video.cache.clone();
    let epoch = request.epoch;
    let cancel = engine.advance(epoch).ok_or_else(superseded)?;
    let job_engine = engine.clone();
    let (path, probe, stamp) = super::library::run_blocking(app, move |s| {
        let result = (|| {
            let path = resolve(&s.db, &s.data_dir, id)?;
            let (probe, stamp) =
                inspect_source(&cache, id, &path, s.sidecar_dir.as_deref(), &cancel)?;
            Ok((path, probe, stamp))
        })();
        if !job_engine.is_current(epoch) {
            return Err(superseded());
        }
        result
    })
    .await?;
    let transcode_error = transcode_failed(&probe);
    engine
        .authorize(request, path, probe, stamp)
        .await
        .map_err(|error| {
            if !engine.is_current(epoch) {
                superseded()
            } else if error.kind() == std::io::ErrorKind::Unsupported {
                eprintln!("video preview: {error}");
                transcode_error
            } else {
                source_io(error)
            }
        })
}

#[tauri::command]
pub fn cancel_video_preview(
    window: WebviewWindow,
    epoch: u64,
    app: AppHandle,
) -> Result<(), IpcError> {
    authorize_main(&window, epoch)?;
    if let Some(video) = app.try_state::<VideoState>() {
        video.engine.cancel(epoch);
    }
    Ok(())
}

fn authorize_main(window: &WebviewWindow, epoch: u64) -> Result<(), IpcError> {
    if window.label() == "main" && (1..=(1_u64 << 53) - 1).contains(&epoch) {
        Ok(())
    } else {
        Err(invalid_request())
    }
}

fn invalid_request() -> IpcError {
    IpcError::new("invalid_video_request", "视频预览请求无效")
}
