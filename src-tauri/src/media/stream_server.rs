// 职责：管理唯一预览世代，并启动仅监听 IPv4 回环的令牌授权媒体服务。
// 输入：可信素材解析器、缓存、已校验源版本和 Rust IPC 请求。
// 输出：绑定当前世代的预览会话；HTTP 从不接收或返回原件路径。
#[cfg(test)]
#[path = "stream_audio_tests.rs"]
mod audio_tests;
#[path = "stream_cover.rs"]
mod cover;
#[path = "stream_dispatch.rs"]
mod dispatch;

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::RngCore;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::cancel::CancelToken;

use super::proxy_cache::{CacheKind, ProxyCache, ProxyKey};
use super::still_http::StillHttp;
use super::stream_body::{Body, Session};
use super::video_contract::{PlaybackRoute, PreviewMode, VideoPreviewRequest, VideoPreviewSession};
use super::video_probe::{SourceStamp, VideoProbe};
use super::{remux, stream_slot, transcode};

const MAX_CONNECTIONS: usize = 8;
type Resolver = dyn Fn(Uuid) -> Option<PathBuf> + Send + Sync;

pub struct PreviewEngine {
    ffmpeg: Option<PathBuf>,
    cache: Arc<ProxyCache>,
    resolve: Arc<Resolver>,
    secret: [u8; 32],
    address: SocketAddrV4,
    active: Mutex<Option<Generation>>,
    listener: Mutex<Option<JoinHandle<()>>>,
    resolver_slots: Arc<Semaphore>,
    pub(crate) still: OnceLock<Arc<StillHttp>>,
}

struct Generation {
    epoch: u64,
    cancel: CancelToken,
    session: Option<Arc<Session>>,
}

impl PreviewEngine {
    pub async fn start(
        ffmpeg: Option<PathBuf>,
        cache: Arc<ProxyCache>,
        resolve: Arc<Resolver>,
    ) -> io::Result<Arc<Self>> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let std::net::SocketAddr::V4(address) = listener.local_addr()? else {
            return Err(io::Error::other("expected IPv4 loopback"));
        };
        let mut secret = [0; 32];
        rand::rng().fill_bytes(&mut secret);
        let engine = Arc::new(Self {
            ffmpeg,
            cache,
            resolve,
            secret,
            address,
            active: Mutex::new(None),
            listener: Mutex::new(None),
            resolver_slots: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            still: OnceLock::new(),
        });
        let weak = Arc::downgrade(&engine);
        let handle = tokio::spawn(async move {
            let capacity = Arc::new(Semaphore::new(MAX_CONNECTIONS));
            while let Ok((socket, remote)) = listener.accept().await {
                if remote.ip() != Ipv4Addr::LOCALHOST {
                    continue;
                }
                let Ok(permit) = capacity.clone().try_acquire_owned() else {
                    continue;
                };
                let Some(engine) = weak.upgrade() else {
                    break;
                };
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = engine.serve(socket).await;
                });
            }
        });
        *engine.listener.lock().unwrap_or_else(|p| p.into_inner()) = Some(handle);
        Ok(engine)
    }

    pub fn advance(&self, epoch: u64) -> Option<CancelToken> {
        let mut active = self.active.lock().unwrap_or_else(|p| p.into_inner());
        if active.as_ref().is_some_and(|old| old.epoch >= epoch) {
            return None;
        }
        if let Some(old) = active.take() {
            old.cancel.cancel();
        }
        let cancel = CancelToken::new();
        *active = Some(Generation {
            epoch,
            cancel: cancel.clone(),
            session: None,
        });
        Some(cancel)
    }

    pub fn cancel(&self, epoch: u64) {
        let mut active = self.active.lock().unwrap_or_else(|p| p.into_inner());
        if active.as_ref().is_some_and(|old| old.epoch > epoch) {
            return;
        }
        if let Some(old) = active.take() {
            old.cancel.cancel();
        }
        let cancel = CancelToken::new();
        cancel.cancel();
        *active = Some(Generation {
            epoch,
            cancel,
            session: None,
        });
    }

    pub fn clear(&self) {
        if let Some(active) = self
            .active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_mut()
        {
            active.cancel.cancel();
            active.session = None;
        }
    }

    pub fn is_current(&self, epoch: u64) -> bool {
        self.generation(epoch).is_some()
    }

    pub fn worker_counts(&self) -> (usize, usize) {
        stream_slot::counts()
    }

    pub async fn authorize(
        &self,
        request: VideoPreviewRequest,
        path: PathBuf,
        probe: VideoProbe,
        stamp: SourceStamp,
    ) -> io::Result<VideoPreviewSession> {
        let (generation, _) = self
            .generation(request.epoch)
            .ok_or_else(stream_slot::cancelled)?;
        let asset = Uuid::parse_str(&request.asset_id)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid preview asset"))?;
        let mut start = transcode::normalized_start(request.start_sec, probe.duration_ms);
        let mut route = transcode::select_route(&probe, stamp.file_size);
        let cover_data_url = self
            .prepare_cover(asset, path.clone(), stamp, &probe, &generation)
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
                self.ffmpeg.clone(),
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
            None if self.ffmpeg.is_some() => {
                start = transcode::live_start(start, &probe);
                result.start_sec = start;
                result.transcode_error = Some(super::video_error::transcode_failed(&probe));
                Body::Live(probe)
            }
            None => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "preview FFmpeg unavailable",
                ));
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

    fn generation(&self, epoch: u64) -> Option<(CancelToken, Option<Arc<Session>>)> {
        let active = self.active.lock().unwrap_or_else(|p| p.into_inner());
        let active = active
            .as_ref()
            .filter(|g| g.epoch == epoch && !g.cancel.is_cancelled())?;
        Some((active.cancel.clone(), active.session.clone()))
    }

    async fn validate(&self, asset: Uuid, expected: PathBuf, stamp: SourceStamp) -> io::Result<()> {
        let resolve = self.resolve.clone();
        let permit = self
            .resolver_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| io::Error::other("preview resolver busy"))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if resolve(asset).as_ref() != Some(&expected) || SourceStamp::read(&expected)? != stamp
            {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "preview source unavailable",
                ));
            }
            Ok(())
        })
        .await?
    }
}

impl Drop for PreviewEngine {
    fn drop(&mut self) {
        self.clear();
        if let Some(listener) = self
            .listener
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            listener.abort();
        }
    }
}
