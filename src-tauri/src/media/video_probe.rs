// 职责：读取适用于预览路由的视频流规格，并按原件版本持久化探测结果。
// 输入：已经过挂载根校验的原件、素材 UUID、文件戳及取消令牌。
// 输出：强探测结果或不可探测；有效缓存命中不启动 Sidecar。
#[path = "video_probe_format.rs"]
mod format;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::cancel::CancelToken;

use super::paths::is_reparse_point;
use super::probe::{input_args, local_file_arg, run_tool, MediaTools};
use super::proxy_cache::{CacheKind, ProxyCache, ProxyKey, MAX_PROBE_BYTES};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceStamp {
    pub file_size: u64,
    pub mtime_ms: i64,
    modified_nanos: i128,
}

impl SourceStamp {
    pub fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !path.is_absolute() || !metadata.is_file() || is_reparse_point(&metadata) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid source path",
            ));
        }
        let modified_nanos = match metadata.modified()?.duration_since(UNIX_EPOCH) {
            Ok(duration) => duration.as_nanos() as i128,
            Err(error) => -(error.duration().as_nanos() as i128),
        };
        let mtime_ms = i64::try_from(modified_nanos.div_euclid(1_000_000))
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "source mtime out of range"))?;
        Ok(Self {
            file_size: metadata.len(),
            mtime_ms,
            modified_nanos,
        })
    }

    pub(super) fn modified_nanos(self) -> i128 {
        self.modified_nanos
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoProbe {
    pub container: String,
    pub audio_only: bool,
    pub cover_stream_index: Option<u32>,
    pub video_codec: String,
    pub pixel_format: Option<String>,
    pub bit_depth: Option<u8>,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
    pub frame_count: Option<u64>,
    pub duration_ms: Option<u64>,
    pub audio_codec: Option<String>,
    pub stream_index: u32,
    pub audio_stream_index: Option<u32>,
}

impl VideoProbe {
    pub fn from_tool_json(json: &[u8]) -> Option<Self> {
        format::parse(json, None)
    }

    pub fn is_native_compatible(&self) -> bool {
        self.container == "mp4"
            && self.video_codec == "h264"
            && self.pixel_format.as_deref() == Some("yuv420p")
            && self.bit_depth == Some(8)
            && self.width % 2 == 0
            && self.height % 2 == 0
            && matches!(self.audio_codec.as_deref(), None | Some("aac"))
    }

    fn valid(&self) -> bool {
        if !format::container_name(&self.container)
            || !self.audio_codec.as_deref().is_none_or(format::token)
            || self.audio_stream_index.is_some() != self.audio_codec.is_some()
        {
            return false;
        }
        if self.audio_only {
            return self.audio_stream_index == Some(self.stream_index)
                && self.cover_stream_index != Some(self.stream_index)
                && self.video_codec.is_empty()
                && self.pixel_format.is_none()
                && self.bit_depth.is_none()
                && self.width == 0
                && self.height == 0
                && self.fps.is_none();
        }
        format::token(&self.video_codec)
            && self.cover_stream_index.is_none()
            && self.pixel_format.as_deref().is_none_or(format::token)
            && self.bit_depth.is_none_or(|depth| (1..=64).contains(&depth))
            && self.width > 0
            && self.height > 0
            && self.fps.is_none_or(|fps| fps.is_finite() && fps > 0.0)
            && self.audio_stream_index != Some(self.stream_index)
    }
}

pub fn probe_cached(
    cache: &ProxyCache,
    asset_id: Uuid,
    path: &Path,
    source: SourceStamp,
    sidecar_dir: Option<&Path>,
    cancel: &CancelToken,
) -> Option<VideoProbe> {
    try_probe_cached(cache, asset_id, path, source, sidecar_dir, cancel)
        .ok()
        .flatten()
}

pub(super) fn try_probe_cached(
    cache: &ProxyCache,
    asset_id: Uuid,
    path: &Path,
    source: SourceStamp,
    sidecar_dir: Option<&Path>,
    cancel: &CancelToken,
) -> io::Result<Option<VideoProbe>> {
    probe_with_resolver(cache, asset_id, path, source, cancel, || {
        MediaTools::discover_ffprobe(sidecar_dir, cancel)
    })
}

pub(crate) fn probe_cached_tool(
    cache: &ProxyCache,
    asset_id: Uuid,
    path: &Path,
    source: SourceStamp,
    ffprobe: Option<&Path>,
    cancel: &CancelToken,
) -> io::Result<Option<VideoProbe>> {
    probe_with_resolver(cache, asset_id, path, source, cancel, || {
        ffprobe.map(Path::to_path_buf)
    })
}

fn probe_with_resolver(
    cache: &ProxyCache,
    asset_id: Uuid,
    path: &Path,
    source: SourceStamp,
    cancel: &CancelToken,
    resolve: impl FnOnce() -> Option<std::path::PathBuf>,
) -> io::Result<Option<VideoProbe>> {
    let mut tool_unavailable = false;
    let result = probe_cached_with(cache, asset_id, path, source, cancel, || {
        let (_, input) = input_args(path)?;
        let local = local_file_arg(path)?;
        let ffprobe = resolve().or_else(|| {
            tool_unavailable = true;
            None
        })?;
        let mut args = argv(&["-v", "error", "-max_alloc", "67108864", "-threads", "1"]);
        args.extend(input);
        args.extend(argv(&[
            "-show_entries",
            concat!(
                "stream=index,codec_type,codec_name,pix_fmt,bits_per_raw_sample,width,height,",
                "avg_frame_rate,r_frame_rate,nb_frames,duration:stream_disposition=attached_pic,default:",
                "format=format_name,duration:format_tags=major_brand"
            ),
            "-of",
            "json",
            "-i",
        ]));
        args.push(local);
        let json = run_tool(&ffprobe, &args, Duration::from_secs(5), 128 * 1024, cancel)?;
        format::parse(&json, Some(path))
    });
    if tool_unavailable {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "FFprobe unavailable",
        ))
    } else {
        Ok(result)
    }
}

pub fn probe_cached_with(
    cache: &ProxyCache,
    asset_id: Uuid,
    path: &Path,
    source: SourceStamp,
    cancel: &CancelToken,
    run_probe: impl FnOnce() -> Option<VideoProbe>,
) -> Option<VideoProbe> {
    let source_is_current =
        || !cancel.is_cancelled() && SourceStamp::read(path).ok() == Some(source);
    if !source_is_current() {
        return None;
    }
    // Version the probe variant independently so older rows without frame/cover data are bypassed.
    let key = ProxyKey::new(asset_id, source, CacheKind::Probe, 1);
    if let Some(probe) = cache.hit_with(&key, read_cached) {
        return source_is_current().then_some(probe);
    }
    if !source_is_current() {
        return None;
    }
    let probe = run_probe().filter(VideoProbe::valid)?;
    if !source_is_current() {
        return None;
    }
    if let Ok(bytes) = serde_json::to_vec(&probe) {
        // Cache I/O failure must not hide a successfully inspected original.
        let _ = cache.store(&key, &bytes);
    }
    source_is_current().then_some(probe)
}

fn read_cached(path: &Path) -> Option<VideoProbe> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_PROBE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_PROBE_BYTES {
        return None;
    }
    let probe: VideoProbe = serde_json::from_slice(&bytes).ok()?;
    probe.valid().then_some(probe)
}

fn argv(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}
