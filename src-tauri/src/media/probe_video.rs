// 职责：以固定本地容器和受限参数读取音视频元数据、提取视频帧。
// 输入：绝对本地路径、媒体类型及经启动验证的 FFmpeg 工具。
// 输出：可用的元数据字段和视频封面 WebP，不写原件。
use std::ffi::OsString;
use std::fs::File;
use std::path::Path;

use serde::Deserialize;

use crate::cancel::CancelToken;
use crate::media::THUMB_MAX_EDGE_PX;
use crate::models::{MediaType, ThumbStatus};

use super::image_thumb::encode_video_frame;
use super::process::{run_source, MediaTools, PROBE_TIMEOUT, RENDER_TIMEOUT};
use super::{tool_output, BackgroundProbeError, ProbeResult};

const PROBE_BYTES: usize = 128 * 1024;
const FRAME_BYTES: usize = 1024 * 1024;
const MAX_FFMPEG_ALLOC: &str = "67108864";

pub(super) fn thumbnail(
    path: &Path,
    source: &File,
    kind: MediaType,
    tools: &MediaTools,
    result: &mut ProbeResult,
    cancel: &CancelToken,
    retry: &mut Option<BackgroundProbeError>,
) -> Option<Vec<u8>> {
    let (format, _) = input_args(path)?;
    result.thumb_status = if tools.available() {
        ThumbStatus::Failed
    } else {
        ThumbStatus::Pending
    };
    let stream = read_stream(path, source, kind, tools, result, cancel, retry)?;
    result.width = stream.width.filter(|&width| width > 0);
    result.height = stream.height.filter(|&height| height > 0);
    result.video_codec = stream
        .codec_name
        .clone()
        .filter(|s| !s.is_empty() && s.len() <= 64);
    let ffmpeg = tools.ffmpeg.as_ref()?;
    let stream_index = stream.index?;
    let (width, height) = (result.width?, result.height?);
    if u64::from(width) * u64::from(height) > 40_000_000 {
        return None;
    }
    let mut args = argv(&[
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-xerror",
        "-max_alloc",
        MAX_FFMPEG_ALLOC,
        "-filter_threads",
        "1",
        "-threads",
        "1",
    ]);
    args.extend(fd_input(format));
    args.push("-i".into());
    args.push("fd:".into());
    args.push("-map".into());
    args.push(format!("0:{stream_index}").into());
    let edge = THUMB_MAX_EDGE_PX;
    // Use the filter's actual dimensions after FFmpeg applies rotation metadata.
    let filter = format!(
        "scale=w='max(1,round(iw*min(1,{edge}/max(iw,ih))))':h='max(1,round(ih*min(1,{edge}/max(iw,ih))))'"
    );
    args.extend(argv(&[
        "-an",
        "-sn",
        "-dn",
        "-frames:v",
        "1",
        "-vf",
        &filter,
        "-threads",
        "1",
        "-c:v",
        "png",
        "-pix_fmt",
        "rgb24",
        "-f",
        "image2pipe",
        "pipe:1",
    ]));
    let stdout = tool_output(
        run_source(ffmpeg, &args, RENDER_TIMEOUT, FRAME_BYTES, cancel, source),
        retry,
    )?;
    encode_video_frame(&stdout, cancel)
}

pub(super) fn read_stream(
    path: &Path,
    source: &File,
    kind: MediaType,
    tools: &MediaTools,
    result: &mut ProbeResult,
    cancel: &CancelToken,
    retry: &mut Option<BackgroundProbeError>,
) -> Option<Stream> {
    let ffprobe = tools.ffprobe.as_ref()?;
    let (format, _) = input_args(path)?;
    let mut args = argv(&["-v", "error", "-max_alloc", MAX_FFMPEG_ALLOC]);
    args.extend(fd_input(format));
    args.extend(argv(&[
        "-select_streams",
        if kind == MediaType::Video {
            "V:0"
        } else {
            "a:0"
        },
        "-show_entries",
        "stream=index,codec_name,width,height,duration:format=duration",
        "-of",
        "json",
        "-i",
    ]));
    args.push("fd:".into());
    let stdout = tool_output(
        run_source(ffprobe, &args, PROBE_TIMEOUT, PROBE_BYTES, cancel, source),
        retry,
    )?;
    let metadata: Metadata = serde_json::from_slice(&stdout).ok()?;
    let stream = metadata.streams.into_iter().next()?;
    result.duration_ms = metadata
        .format
        .as_ref()
        .and_then(|f| duration_ms(f.duration.as_deref()))
        .or_else(|| duration_ms(stream.duration.as_deref()));
    Some(stream)
}

pub(crate) fn input_args(path: &Path) -> Option<(&'static str, Vec<OsString>)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    // Do not auto-probe: playlist, concat, crypto, and network demuxers are never selected.
    let format = match ext.as_str() {
        "mp4" | "m4v" | "mov" | "3gp" | "m4a" => "mov",
        "mkv" | "webm" => "matroska",
        "avi" => "avi",
        "mpg" | "mpeg" => "mpeg",
        "mts" | "m2ts" | "ts" => "mpegts",
        "wmv" | "wma" => "asf",
        "flv" => "flv",
        "mxf" => "mxf",
        "mp3" => "mp3",
        "wav" => "wav",
        "flac" => "flac",
        "aac" => "aac",
        "ogg" | "opus" => "ogg",
        "aif" | "aiff" => "aiff",
        _ => return None,
    };
    Some((format, common_input(format)))
}

fn common_input(format: &str) -> Vec<OsString> {
    let mut args = argv(&[
        "-protocol_whitelist",
        "file",
        "-probesize",
        "8388608",
        "-analyzeduration",
        "2000000",
        "-f",
        format,
    ]);
    if format == "mov" {
        args.extend(argv(&["-enable_drefs", "0", "-use_absolute_path", "0"]));
    }
    args
}

pub(super) fn fd_input(format: &str) -> Vec<OsString> {
    let mut args = common_input(format);
    args[1] = "fd".into();
    args
}

pub(crate) fn local_file_arg(path: &Path) -> Option<OsString> {
    if !path.is_absolute() {
        return None;
    }
    // An explicit file: URL is consumed by FFmpeg's file protocol without URL decoding.
    // This avoids interpreting a filename containing punctuation as a URL or option.
    let mut arg = OsString::from("file:");
    arg.push(path);
    Some(arg)
}

pub(super) fn argv(strings: &[&str]) -> Vec<OsString> {
    strings.iter().map(OsString::from).collect()
}

#[derive(Deserialize)]
struct Metadata {
    #[serde(default)]
    streams: Vec<Stream>,
    format: Option<Format>,
}

#[derive(Deserialize)]
pub(super) struct Stream {
    index: Option<u32>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    duration: Option<String>,
}

#[derive(Deserialize)]
struct Format {
    duration: Option<String>,
}

fn duration_ms(value: Option<&str>) -> Option<i64> {
    let milliseconds = (value?.parse::<f64>().ok()? * 1000.0).round();
    (milliseconds.is_finite() && milliseconds >= 0.0 && milliseconds < i64::MAX as f64)
        .then_some(milliseconds as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_tool_durations() {
        assert_eq!(duration_ms(Some("1.2346")), Some(1235));
        for value in ["N/A", "NaN", "inf", "1e25", "-1"] {
            assert_eq!(duration_ms(Some(value)), None);
        }
    }

    #[test]
    fn accepts_only_explicitly_supported_containers() {
        assert!(input_args(Path::new("A.MP4")).is_some());
        assert!(input_args(Path::new("playlist.m3u8")).is_none());
        assert!(local_file_arg(Path::new("-help.mp4")).is_none());
    }
}
