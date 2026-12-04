// 职责：按媒体类型探测元数据，并安全发布可重建缩略图。
// 输入：扫描器验证过的本地原件、素材 UUID、缓存根和取消令牌。
// 输出：可提交的元数据、缩略图状态及相对于缓存根的路径。
#[path = "probe_audio.rs"]
mod audio;
#[path = "probe_image.rs"]
mod image_thumb;
#[path = "probe_process.rs"]
mod process;
#[path = "probe_video.rs"]
mod video;

use std::fs::{self, File};
use std::path::Path;

use crate::cancel::CancelToken;
use crate::models::{MediaType, ThumbStatus};

pub(crate) use process::{inspect_tool, run as run_tool, MediaTools, ToolError};
pub(crate) use video::{input_args, local_file_arg};

#[derive(Debug)]
pub(crate) struct ProbeResult {
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
    pub(crate) duration_ms: Option<i64>,
    pub(crate) video_codec: Option<String>,
    pub(crate) thumb_status: ThumbStatus,
    pub(crate) thumb_rel_path: Option<String>,
}

impl ProbeResult {
    fn new(thumb_status: ThumbStatus) -> Self {
        Self {
            width: None,
            height: None,
            duration_ms: None,
            video_codec: None,
            thumb_status,
            thumb_rel_path: None,
        }
    }
}

pub(crate) fn classify(path: &Path) -> (MediaType, String) {
    let ext = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let media_type = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "tif" | "tiff" | "heic" | "heif"
        | "avif" | "psd" | "exr" | "ico" | "svg" => MediaType::Image,
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "mpg" | "mpeg" | "wmv" | "flv" | "mts"
        | "m2ts" | "ts" | "3gp" | "mxf" | "braw" | "r3d" => MediaType::Video,
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "opus" | "aif" | "aiff" | "wma" => {
            MediaType::Audio
        }
        _ => MediaType::Other,
    };
    (media_type, ext)
}

/// Cache keys may be the legacy asset UUID or an asset UUID plus a unique generation.
pub(crate) fn thumbnail_rel_path(cache_key: &str) -> String {
    if cache_key_parts(cache_key).is_none() {
        return String::new();
    }
    format!("{}/{cache_key}.webp", &cache_key[..2])
}

fn cache_key_parts(cache_key: &str) -> Option<(&str, &str)> {
    let (asset, generation) = cache_key.split_once('.').unwrap_or((cache_key, cache_key));
    super::still_contract::canonical_id(asset)?;
    super::still_contract::canonical_id(generation)?;
    Some((asset, generation))
}

pub(crate) fn valid_thumbnail_rel_path(asset_id: &str, stored: &str) -> bool {
    let Some((_, key)) = stored.split_once('/') else {
        return false;
    };
    let Some(key) = key.strip_suffix(".webp") else {
        return false;
    };
    cache_key_parts(key).is_some_and(|(asset, _)| asset == asset_id)
        && thumbnail_rel_path(key) == stored
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackgroundProbeError {
    Locked,
    Inaccessible,
    TimedOut,
    Cancelled,
}

fn tool_output(
    output: Result<Vec<u8>, process::ToolError>,
    retry: &mut Option<BackgroundProbeError>,
) -> Option<Vec<u8>> {
    match output {
        Ok(data) => Some(data),
        Err(process::ToolError::TimedOut) => {
            *retry = Some(BackgroundProbeError::TimedOut);
            None
        }
        Err(process::ToolError::Cancelled) => {
            *retry = Some(BackgroundProbeError::Cancelled);
            None
        }
        Err(process::ToolError::Failed | process::ToolError::Missing | process::ToolError::Denied) => None,
    }
}

pub(crate) fn probe(
    path: &Path,
    asset_id: &str,
    cache_root: &Path,
    media_type: MediaType,
    ext: &str,
    tools: &MediaTools,
    cancel: &CancelToken,
) -> ProbeResult {
    let Ok(source) = super::fingerprint::open_original(path) else {
        return ProbeResult::new(ThumbStatus::Pending);
    };
    background_probe(
        path, &source, asset_id, cache_root, media_type, ext, tools, cancel,
    )
    .unwrap_or_else(|_| ProbeResult::new(ThumbStatus::Pending))
}

pub(super) fn background_probe(
    path: &Path,
    source: &File,
    cache_key: &str,
    cache_root: &Path,
    media_type: MediaType,
    ext: &str,
    tools: &MediaTools,
    cancel: &CancelToken,
) -> Result<ProbeResult, BackgroundProbeError> {
    use super::still_contract::StillError;
    if cancel.is_cancelled() {
        return Err(BackgroundProbeError::Cancelled);
    }
    let mut result = ProbeResult::new(ThumbStatus::Unsupported);
    if super::still_contract::is_still(ext) {
        match cache_key_parts(cache_key)
            .ok_or(StillError::Unavailable)
            .and_then(|(_, generation)| {
                super::still_http::scan_thumb(path, source, generation, cache_root, cancel)
            }) {
            Ok(key) => {
                result.thumb_status = ThumbStatus::Ready;
                result.thumb_rel_path = Some(key);
            }
            Err(StillError::TimedOut) => return Err(BackgroundProbeError::TimedOut),
            Err(StillError::Busy) if cancel.is_cancelled() => {
                return Err(BackgroundProbeError::Cancelled)
            }
            Err(StillError::Busy | StillError::Unavailable) => {
                result.thumb_status = ThumbStatus::Pending
            }
            Err(_) => result.thumb_status = ThumbStatus::Failed,
        }
        return Ok(result);
    }
    let mut retry = None;
    let data = match media_type {
        MediaType::Image => match image_thumb::thumbnail(source, ext, &mut result, cancel) {
            Ok(data) => data,
            Err(e) if matches!(e.raw_os_error(), Some(32 | 33)) => {
                return Err(BackgroundProbeError::Locked)
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(BackgroundProbeError::Inaccessible)
            }
            Err(_) => None,
        },
        MediaType::Video => video::thumbnail(
            path,
            source,
            media_type,
            tools,
            &mut result,
            cancel,
            &mut retry,
        ),
        MediaType::Audio => audio::thumbnail(path, source, tools, &mut result, cancel, &mut retry),
        MediaType::Other => None,
    };
    if let Some(error) = retry {
        return Err(error);
    }
    if cancel.is_cancelled() {
        return Err(BackgroundProbeError::Cancelled);
    }
    if let Some(data) = data {
        let relative = thumbnail_rel_path(cache_key);
        if !relative.is_empty() && publish(cache_root, &relative, &data, cancel).is_ok() {
            result.thumb_status = ThumbStatus::Ready;
            result.thumb_rel_path = Some(relative);
        }
    }
    if cancel.is_cancelled() && result.thumb_status != ThumbStatus::Ready {
        return Err(BackgroundProbeError::Cancelled);
    }
    Ok(result)
}

pub(super) fn discard_candidate(cache_root: &Path, relative: &str, ext: &str) {
    if super::still_contract::is_still(ext) {
        if let Some(cache) = cache_root
            .parent()
            .and_then(|root| super::proxy_cache::ProxyCache::for_scan(root).ok())
        {
            let _ = cache.discard_still_thumb(relative);
        }
    } else if let Ok(path) = super::paths::resolve_current_file(cache_root, Path::new(relative)) {
        let _ = fs::remove_file(path);
    }
}

fn publish(
    cache_root: &Path,
    relative: &str,
    data: &[u8],
    cancel: &CancelToken,
) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Write};

    let output = cache_root.join(relative);
    let shard = output.parent().expect("validated relative thumbnail path");
    for dir in [cache_root, shard] {
        match fs::create_dir(dir) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let meta = fs::symlink_metadata(dir)?;
        if !meta.is_dir() || super::paths::is_reparse_point(&meta) {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "Unsafe thumbnail directory",
            ));
        }
    }
    let mut temp = tempfile::Builder::new()
        .prefix(".thumb-")
        .tempfile_in(shard)?;
    temp.write_all(data)?;
    temp.flush()?;
    if cancel.is_cancelled() {
        return Err(Error::new(ErrorKind::Interrupted, "thumbnail canceled"));
    }
    temp.persist(output)?;
    Ok(())
}

#[cfg(test)]
#[path = "probe_shared_tests.rs"]
mod shared_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_and_forms_only_canonical_cache_keys() {
        assert_eq!(
            classify(Path::new("A.MKV")),
            (MediaType::Video, "mkv".into())
        );
        assert_eq!(classify(Path::new("README")), (MediaType::Other, "".into()));
        assert_eq!(
            thumbnail_rel_path("abcd1234-1234-1234-1234-123456789abc"),
            "ab/abcd1234-1234-1234-1234-123456789abc.webp"
        );
        assert!(thumbnail_rel_path("../x").is_empty());
    }
}
