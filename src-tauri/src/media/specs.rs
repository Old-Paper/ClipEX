// 职责：只在明确请求时复验原件、读取或构建专业规格缓存。
// 输入：SQLite 在线素材 UUID、应用数据目录、受限探测器配置。
// 输出：不含路径、可持久缓存的规格；限制未命中的并发工作。
#[path = "specs_av.rs"]
mod av;
#[path = "specs_still.rs"]
mod still;
pub(super) use still::dimensions;

use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use super::{
    probe::classify,
    proxy_cache::{CacheKind, ProxyCache, ProxyKey, MAX_PROBE_BYTES},
    still_contract::canonical_id,
    still_worker::open_plain,
    video_probe::SourceStamp,
};
use crate::{
    cancel::CancelToken,
    state::AppState,
    models::{AssetMediaSpecs, IpcError, MediaType},
};

// This namespace also versions the metadata and loudness algorithms independently of 11A/11B.
const SPECS_VARIANT: u64 = u64::from_le_bytes(*b"specs\0\0\x02");
const PARTIAL_RETRY_SECONDS: u64 = 60;
static AV_WORK: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize)]
struct CachedSpecs {
    specs: AssetMediaSpecs,
    retry_after: Option<u64>,
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn get_asset_media_specs(
    state: &AppState,
    cache: &ProxyCache,
    asset_id: &str,
) -> Result<AssetMediaSpecs, IpcError> {
    get_asset_media_specs_with(state, cache, asset_id, true)
}

/// With tools disabled, a cached audio/video result still resolves; no discovery or subprocess runs.
pub fn get_asset_media_specs_with(
    state: &AppState,
    cache: &ProxyCache,
    asset_id: &str,
    allow_tools: bool,
) -> Result<AssetMediaSpecs, IpcError> {
    let db = &state.db;
    let data_dir = &state.data_dir;
    let id = canonical_id(asset_id).ok_or_else(unavailable)?;
    let info = db
        .resolve_asset_path(asset_id, data_dir)
        .map_err(|_| offline())?;
    let path = Path::new(&info.abs_path);
    let stamp = SourceStamp::read(path).map_err(|_| offline())?;
    let current = || {
        // Re-resolve the online location as well as its file stamp before using captured metadata.
        db.resolve_asset_path(asset_id, data_dir)
            .is_ok_and(|now| now.abs_path == info.abs_path)
            && SourceStamp::read(path).ok() == Some(stamp)
    };
    let key = ProxyKey::new(id, stamp, CacheKind::Probe, SPECS_VARIANT);
    let hit = || cache.hit_with(&key, |path| read_cached(path, stamp));
    if let Some(specs) = hit() {
        return current().then_some(specs).ok_or_else(unavailable);
    }
    let (kind, ext) = classify(path);
    let (specs, cacheable) = match kind {
        MediaType::Video | MediaType::Audio => {
            if !allow_tools {
                return Err(unavailable());
            }
            let _permit = AV_WORK.try_lock().map_err(|_| {
                IpcError::new(
                    "media_specs_busy",
                    "Another media inspection is in progress",
                )
            })?;
            if let Some(specs) = hit() {
                return current().then_some(specs).ok_or_else(unavailable);
            }
            if !current() {
                return Err(unavailable());
            }
            let cancel = CancelToken::new();
            let tools = state.media_engine.tools(&cancel);
            let result = if kind == MediaType::Video {
                av::video(cache, id, path, stamp, &tools, &cancel)
            } else {
                av::audio(path, stamp, &tools, &ext, &cancel)
            };
            // Keep the permit through publication so another request cannot duplicate this work.
            let (specs, cacheable) = result.ok_or_else(unavailable)?;
            return publish(specs, cacheable, cache, &key, current);
        }
        MediaType::Image if still::supported(&ext) => (
            still::inspect(path, stamp, &ext).ok_or_else(|| {
                IpcError::new("media_specs_decode", "Could not read the image header")
            })?,
            true,
        ),
        _ => (other(stamp), true),
    };
    publish(specs, cacheable, cache, &key, current)
}

fn publish(
    specs: AssetMediaSpecs,
    complete: bool,
    cache: &ProxyCache,
    key: &ProxyKey,
    current: impl Fn() -> bool,
) -> Result<AssetMediaSpecs, IpcError> {
    if !current() {
        return Err(unavailable());
    }
    let entry = CachedSpecs {
        specs,
        // Debounce retry after an unavailable/timed-out tool. Confirmed silence is complete.
        retry_after: (!complete).then(|| now_seconds().saturating_add(PARTIAL_RETRY_SECONDS)),
    };
    if let Ok(bytes) = serde_json::to_vec(&entry) {
        // As in 11A, inability to write a rebuildable cache need not hide valid specs.
        let _ = cache.store(key, &bytes);
    }
    current().then_some(entry.specs).ok_or_else(unavailable)
}

fn read_cached(path: &Path, stamp: SourceStamp) -> Option<AssetMediaSpecs> {
    let mut bytes = Vec::new();
    open_plain(path, false)
        .ok()?
        .take(MAX_PROBE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_PROBE_BYTES {
        return None;
    }
    let entry: CachedSpecs = serde_json::from_slice(&bytes).ok()?;
    let now = now_seconds();
    if entry
        .retry_after
        .is_some_and(|retry| retry <= now || retry - now > PARTIAL_RETRY_SECONDS)
    {
        return None;
    }
    let (size, mtime) = match &entry.specs {
        AssetMediaSpecs::Video {
            file_size,
            modified_at_ms,
            ..
        }
        | AssetMediaSpecs::Audio {
            file_size,
            modified_at_ms,
            ..
        }
        | AssetMediaSpecs::Image {
            file_size,
            modified_at_ms,
            ..
        }
        | AssetMediaSpecs::Psd {
            file_size,
            modified_at_ms,
            ..
        }
        | AssetMediaSpecs::Exr {
            file_size,
            modified_at_ms,
            ..
        }
        | AssetMediaSpecs::Other {
            file_size,
            modified_at_ms,
        } => (*file_size, *modified_at_ms),
    };
    (size == stamp.file_size && mtime == stamp.mtime_ms).then_some(entry.specs)
}

fn other(stamp: SourceStamp) -> AssetMediaSpecs {
    AssetMediaSpecs::Other {
        file_size: stamp.file_size,
        modified_at_ms: stamp.mtime_ms,
    }
}

fn offline() -> IpcError {
    IpcError::new("media_specs_offline", "The original file is not available")
}

pub(crate) fn unavailable() -> IpcError {
    IpcError::new(
        "media_specs_unavailable",
        "Media specifications are unavailable",
    )
}
