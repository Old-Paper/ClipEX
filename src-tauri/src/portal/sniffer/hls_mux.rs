// 职责：用既有受控 Job 将完全本地化的 HLS 文件无重编码转封装。
// 输入：受信 FFmpeg、已清洗的本地列表、私有目录和时间预算。
// 输出：经无覆盖发布的 MP4 或 M4A 和实际素材类别。
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::{NamedTempFile, TempDir};

use crate::cancel::CancelToken;
use crate::media::probe::{local_file_arg, run_tool, MediaTools};
use crate::models::{IpcError, MediaType};

use super::super::http::{disk, error};
use super::super::Downloaded;

const MUX_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_OUTPUT: u64 = 1024 * 1024 * 1024;

pub(super) fn discover(sidecar: Option<&Path>, cancel: &CancelToken) -> Result<PathBuf, IpcError> {
    require_tool(MediaTools::discover_ffmpeg(sidecar, cancel))
}

pub(super) fn require_tool(tool: Option<PathBuf>) -> Result<PathBuf, IpcError> {
    tool.ok_or_else(|| error("sniffer_ffmpeg_missing", "需要 FFmpeg 才能保存 HLS 素材"))
}

pub(super) fn remux(
    tool: PathBuf,
    _work: TempDir,
    input: PathBuf,
    parent: &Path,
    timeout: Duration,
    cancel: &CancelToken,
) -> Result<(NamedTempFile, Downloaded), IpcError> {
    let output = tempfile::Builder::new()
        .prefix("sniffer-mux-")
        .suffix(".mp4")
        .tempfile_in(parent)
        .map_err(disk)?;
    let mut args = argv(&[
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-xerror",
        "-y",
        "-max_alloc",
        "67108864",
        "-protocol_whitelist",
        "file,crypto",
        "-format_whitelist",
        "hls",
        "-allowed_extensions",
        "m3u8,ts,mp4,aac,mp3,ac3,eac3",
        "-seg_format_options",
        "format_whitelist=mpegts,mov,mp3,aac,ac3,eac3:enable_drefs=0:use_absolute_path=0",
        "-f",
        "hls",
        "-i",
    ]);
    args.push(local_file_arg(&input).ok_or_else(failed)?);
    args.extend(argv(&[
        "-map",
        "0:v:0?",
        "-map",
        "0:a:0?",
        "-sn",
        "-dn",
        "-c",
        "copy",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-fs",
        "1073741824",
        "-f",
        "mp4",
        "-stats_period",
        "60",
        "-progress",
        "pipe:1",
    ]));
    args.push(local_file_arg(output.path()).ok_or_else(failed)?);
    let progress = run_tool(&tool, &args, timeout.min(MUX_TIMEOUT), 16 * 1024, cancel);
    if cancel.is_cancelled() {
        return Err(error("sniffer_cancelled", "素材操作已取消"));
    }
    let progress = progress.ok_or_else(failed)?;
    let length = output.as_file().metadata().map_err(disk)?.len();
    if length == 0
        || length >= MAX_OUTPUT
        || !progress.ends_with(b"progress=end\n") && !progress.ends_with(b"progress=end\r\n")
    {
        return Err(failed());
    }
    let has_video = String::from_utf8_lossy(&progress).lines().any(|line| {
        line.strip_prefix("frame=")
            .and_then(|frame| frame.trim().parse::<u64>().ok())
            .is_some_and(|frame| frame > 0)
    });
    let (extension, media_type) = if has_video {
        (".mp4", MediaType::Video)
    } else {
        (".m4a", MediaType::Audio)
    };
    Ok((
        output,
        Downloaded {
            extension,
            media_type,
        },
    ))
}

fn argv(strings: &[&str]) -> Vec<OsString> {
    strings.iter().map(OsString::from).collect()
}

pub(super) fn failed() -> IpcError {
    error(
        "sniffer_hls_remux",
        "FFmpeg 无法转封装 HLS 素材，或操作超时",
    )
}
