// 职责：只读复用详情栏已生成的音视频规格缓存，不运行探测器或更新缓存。
// 输入：在线挂载、已分页的素材资产及应用私有目录。
// 输出：仅对文件戳匹配的记录补充时长、分辨率、帧率与 LUFS。
use std::{fs, io::Read, path::Path, time::UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    db::MediaRoot, folders::paths::PinnedDir, media::paths::is_reparse_point,
    models::AssetMediaSpecs,
};

use super::{open_root, projection::Asset};

#[derive(Default, Serialize)]
pub(super) struct Summary {
    pub duration_ms: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub(super) audio_codec: Option<String>,
    pub(super) sample_rate: Option<u32>,
    pub(super) channels: Option<u32>,
    pub(super) frame_rate: Option<f64>,
    pub(super) lufs: Option<f64>,
}

impl Summary {
    pub(super) fn enrich(&mut self, specs: AssetMediaSpecs) {
        use super::projection::safe_text;
        match specs {
            AssetMediaSpecs::Audio {
                duration_ms,
                audio_codec,
                sample_rate,
                channels,
                integrated_lufs,
                ..
            } => {
                self.duration_ms = duration_ms.or(self.duration_ms);
                self.audio_codec = safe_text(audio_codec, 64);
                self.sample_rate = sample_rate;
                self.channels = channels;
                self.lufs = integrated_lufs;
            }
            AssetMediaSpecs::Video {
                duration_ms,
                width,
                height,
                video_codec,
                fps,
                audio,
                ..
            } => {
                self.duration_ms = duration_ms.or(self.duration_ms);
                self.width = Some(width);
                self.height = Some(height);
                self.video_codec = safe_text(video_codec, 64).or(self.video_codec.take());
                self.frame_rate = fps;
                if let Some(audio) = audio {
                    self.audio_codec = safe_text(audio.audio_codec, 64);
                    self.sample_rate = audio.sample_rate;
                    self.channels = audio.channels;
                    self.lufs = audio.integrated_lufs;
                }
            }
            _ => (),
        }
    }
}

// Namespace used by media/specs.rs and media/proxy_cache.rs. A version change
// safely makes MCP return unknown values until this reader is updated.
const CACHE_VERSION: u32 = 1;
const SPECS_VARIANT: &[u8; 8] = b"specs\0\0\x02";

#[derive(Deserialize)]
struct Payload {
    specs: AssetMediaSpecs,
}

#[derive(Deserialize)]
struct Sidecar {
    mime: String,
    byte_size: usize,
    generator_version: u32,
    source: Stamp,
}

#[derive(Deserialize)]
struct Stamp {
    file_size: u64,
    mtime_ms: i64,
}

pub(super) fn enrich(data: &Path, roots: &[MediaRoot], items: &mut [Asset]) {
    let Ok(cache) = PinnedDir::existing(&data.join("cache/media_preview")) else {
        return;
    };
    for item in items.iter_mut().filter(|item| item.is_av()) {
        let Some(root) = roots.iter().find(|r| r.root_id == item.root_id) else {
            continue;
        };
        let Some(specs) = cached(&cache, root, data, &item.asset_id, &item.relative_path) else {
            continue;
        };
        match specs {
            AssetMediaSpecs::Audio {
                duration_ms,
                integrated_lufs,
                ..
            } => {
                item.duration_ms = duration_ms.or(item.duration_ms);
                item.lufs = integrated_lufs;
            }
            AssetMediaSpecs::Video {
                duration_ms,
                width,
                height,
                fps,
                audio,
                ..
            } => {
                item.duration_ms = duration_ms.or(item.duration_ms);
                item.width = Some(width);
                item.height = Some(height);
                item.frame_rate = fps;
                item.lufs = audio.and_then(|stream| stream.integrated_lufs);
            }
            _ => (),
        }
    }
}

pub(super) fn cached(
    cache: &PinnedDir,
    root: &MediaRoot,
    data: &Path,
    asset_id: &str,
    relative_path: &str,
) -> Option<AssetMediaSpecs> {
    let id = Uuid::parse_str(asset_id).ok()?;
    let (dir, leaf) = relative_path
        .rsplit_once('/')
        .unwrap_or(("", relative_path));
    crate::folders::paths::relative(relative_path).ok()?;
    let mut dir_guard = open_root(root, data)?;
    dir_guard.descend(dir).ok()?;
    let path = dir_guard.path.join(leaf);
    let (stamp, nanos) = stamp(&path)?;
    let mut hash = Sha256::new();
    hash.update(CACHE_VERSION.to_le_bytes());
    hash.update(id.as_bytes());
    hash.update(stamp.file_size.to_le_bytes());
    hash.update(nanos.to_le_bytes());
    hash.update(b"json");
    hash.update(SPECS_VARIANT);
    let digest = format!("{:x}", hash.finalize());
    let mut bucket = cache.clone();
    bucket.descend(&digest[62..]).ok()?;
    let meta: Sidecar = bounded(&bucket.path.join(format!("{digest}.json.meta")), 192)?;
    let bytes = plain_bytes(&bucket.path.join(format!("{digest}.json")), 8192)?;
    if meta.mime != "application/json"
        || meta.generator_version != CACHE_VERSION
        || meta.byte_size != bytes.len()
        || (meta.source.file_size, meta.source.mtime_ms) != (stamp.file_size, stamp.mtime_ms)
    {
        return None;
    }
    let payload: Payload = serde_json::from_slice(&bytes).ok()?;
    let (size, mtime) = match &payload.specs {
        AssetMediaSpecs::Audio {
            file_size,
            modified_at_ms,
            ..
        }
        | AssetMediaSpecs::Video {
            file_size,
            modified_at_ms,
            ..
        } => (*file_size, *modified_at_ms),
        _ => return None,
    };
    let (_, latest_nanos) = self::stamp(&path)?;
    (size == stamp.file_size && mtime == stamp.mtime_ms && latest_nanos == nanos)
        .then_some(payload.specs)
}

fn stamp(path: &Path) -> Option<(Stamp, i128)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || is_reparse_point(&meta) {
        return None;
    }
    let nanos = match meta.modified().ok()?.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    Some((
        Stamp {
            file_size: meta.len(),
            mtime_ms: i64::try_from(nanos.div_euclid(1_000_000)).ok()?,
        },
        nanos,
    ))
}

fn bounded<T: serde::de::DeserializeOwned>(path: &Path, max: u64) -> Option<T> {
    serde_json::from_slice(&plain_bytes(path, max)?).ok()
}

fn plain_bytes(path: &Path, max: u64) -> Option<Vec<u8>> {
    let before = fs::symlink_metadata(path).ok()?;
    if !before.is_file() || before.len() > max || is_reparse_point(&before) {
        return None;
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = opts.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > max || is_reparse_point(&meta) {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}
