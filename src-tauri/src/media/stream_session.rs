// 职责：按已授权原件与工具快照协商当前世代的播放策略。
// 输入：已探测媒体、有限缓存及当前请求所选 FFmpeg。
// 输出：原生路径、缓存会话或可取消的回环实时流。
use super::*;
use crate::media::{
    proxy_cache::{CacheKind, ProxyKey},
    remux,
    stream_body::Body,
    transcode,
    video_contract::{PlaybackRoute, PreviewMode, VideoPreviewRequest, VideoPreviewSession},
    video_probe::VideoProbe,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

impl PreviewEngine {
    pub async fn authorize(
        &self,
        request: VideoPreviewRequest,
        path: PathBuf,
        probe: VideoProbe,
        stamp: SourceStamp,
        ffmpeg: Option<PathBuf>,
    ) -> io::Result<VideoPreviewSession> {
        let (generation, _) = self
            .generation(request.epoch)
            .ok_or_else(stream_slot::cancelled)?;
        let asset = Uuid::parse_str(&request.asset_id)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid preview asset"))?;
        let mut start = transcode::normalized_start(request.start_sec, probe.duration_ms);
        let mut route = if request.force_transcode {
            PlaybackRoute::LiveStream
        } else {
            transcode::select_route(&probe, stamp.file_size)
        };
        let cover_data_url = self
            .prepare_cover(
                asset,
                path.clone(),
                stamp,
                &probe,
                ffmpeg.clone(),
                &generation,
            )
            .await?;
        let mut result = VideoPreviewSession {
            route,
            url: String::new(),
            native_path: None,
            duration_ms: probe.duration_ms.unwrap_or(0) as f64,
            start_sec: start,
            audio_only: probe.audio_only,
            cover_data_url,
            transcode_error: None,
        };
        if route == PlaybackRoute::Direct {
            if !self.is_current(request.epoch) {
                return Err(stream_slot::cancelled());
            }
            result.native_path = Some(
                path.into_os_string()
                    .into_string()
                    .map_err(|_| io::Error::other("non-Unicode preview path"))?,
            );
            return Ok(result);
        }
        let mut cached = None;
        if route == PlaybackRoute::RemuxCache {
            let key = ProxyKey::new(asset, stamp, CacheKind::Mp4, u64::from(probe.audio_only));
            cached = remux::prepare(
                self.cache.clone(),
                key,
                ffmpeg.clone(),
                path.clone(),
                stamp,
                probe.clone(),
                generation.clone(),
            )
            .await
            .ok();
            if cached.is_none() {
                route = PlaybackRoute::LiveStream;
            }
        }
        let body = match cached {
            Some(path) => Body::Cached(path),
            None => {
                let ffmpeg = ffmpeg.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "preview FFmpeg unavailable")
                })?;
                start = transcode::live_start(start, &probe);
                result.start_sec = start;
                result.transcode_error = Some(crate::media::video_error::transcode_failed(&probe));
                Body::Live(probe, ffmpeg)
            }
        };
        let mut active = self.active.lock().unwrap_or_else(|p| p.into_inner());
        let current = active
            .as_mut()
            .filter(|g| g.epoch == request.epoch && !g.cancel.is_cancelled())
            .filter(|g| g.session.is_none())
            .ok_or_else(stream_slot::cancelled)?;
        current.session = Some(Arc::new(Session {
            asset,
            mode: request.mode,
            start,
            source: path,
            stamp,
            body,
            audio_only: result.audio_only,
            streaming: Default::default(),
        }));
        let mode = if request.mode == PreviewMode::Hover {
            "hover"
        } else {
            "quicklook"
        };
        let token = URL_SAFE_NO_PAD.encode(self.secret);
        result.route = route;
        result.url = format!(
            "http://{}/media?asset_id={asset}&mode={mode}&t={start:.3}&epoch={}&token={token}",
            self.address, request.epoch
        );
        Ok(result)
    }
}
