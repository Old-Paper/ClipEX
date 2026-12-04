// 职责：按本地视频预览失败原因构建脱敏 IPC 错误。
// 输入：已授权原件、探测缓存、工具状态和可信流规格。
// 输出：原件版本及探测结果，或具名中文错误。
use std::{io, path::Path};

use uuid::Uuid;

use crate::{cancel::CancelToken, models::IpcError};

use super::{
    proxy_cache::ProxyCache,
    video_probe::{probe_cached_tool, SourceStamp, VideoProbe},
};

pub fn inspect_source(
    cache: &ProxyCache,
    id: Uuid,
    path: &Path,
    sidecar_dir: Option<&Path>,
    cancel: &CancelToken,
) -> Result<(VideoProbe, SourceStamp), IpcError> {
    let ffprobe = super::probe::MediaTools::discover_ffprobe(sidecar_dir, cancel);
    inspect_with_tool(cache, id, path, ffprobe.as_deref(), cancel)
}

pub(crate) fn inspect_with_tool(
    cache: &ProxyCache,
    id: Uuid,
    path: &Path,
    ffprobe: Option<&Path>,
    cancel: &CancelToken,
) -> Result<(VideoProbe, SourceStamp), IpcError> {
    let stamp = SourceStamp::read(path).map_err(source_io)?;
    if stamp.file_size == 0 {
        eprintln!("video preview: empty source {path:?}");
        return Err(damaged());
    }
    let probe = probe_cached_tool(cache, id, path, stamp, ffprobe, cancel);
    if cancel.is_cancelled() {
        return Err(superseded());
    }
    if SourceStamp::read(path).map_err(source_io)? != stamp {
        return Err(superseded());
    }
    match probe {
        Ok(Some(probe)) => Ok((probe, stamp)),
        Ok(None) => {
            eprintln!("video preview: no usable streams in {path:?} or FFprobe failed");
            Err(IpcError::new(
                "video_probe_failed",
                "媒体探测失败：编码不受支持或文件损坏",
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::Unsupported => Err(engine_unavailable()),
        Err(error) => Err(source_io(error)),
    }
}

pub fn transcode_failed(probe: &VideoProbe) -> IpcError {
    let codec = if probe.audio_only {
        probe.audio_codec.as_deref().unwrap_or("")
    } else {
        probe.video_codec.as_str()
    };
    let pixel = if probe.audio_only {
        "无视频"
    } else {
        safe_token(probe.pixel_format.as_deref().unwrap_or(""))
    };
    IpcError::new(
        "video_transcode_failed",
        format!("预览转码失败（编码：{}/{pixel}）", safe_token(codec)),
    )
}

fn safe_token(value: &str) -> &str {
    if !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'_')
    {
        value
    } else {
        "未知"
    }
}

pub(crate) fn source_io(error: io::Error) -> IpcError {
    eprintln!("video preview: {error}");
    if error.kind() == io::ErrorKind::NotFound {
        missing()
    } else {
        unavailable()
    }
}

pub(crate) fn missing() -> IpcError {
    IpcError::new("video_source_missing", "原文件不存在或已被移动")
}

pub(crate) fn engine_unavailable() -> IpcError {
    IpcError::new(
        "media_engine_unavailable",
        "媒体引擎不可用，请在设置中检查 FFmpeg 和 FFprobe",
    )
}

fn damaged() -> IpcError {
    IpcError::new("video_source_damaged", "文件已损坏或为空（0 B），无法预览")
}

pub(crate) fn unavailable() -> IpcError {
    IpcError::new("video_preview_unavailable", "视频预览暂不可用")
}

pub(crate) fn superseded() -> IpcError {
    IpcError::new("video_preview_superseded", "预览请求已切换")
}
