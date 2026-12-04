// 职责：选择原生播放、重封装或受限实时转码，建立 VP8/Opus WebM 命令。
// 输入：可信探测结果、验证过的本地文件、规范化起播时间和预览模式。
// 输出：确定的播放路线及给单槽 FFmpeg 执行器使用的参数。
#[cfg(test)]
#[path = "transcode_tests.rs"]
mod tests;

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::time::Duration;

use tokio::sync::mpsc;

use super::probe::{input_args, local_file_arg};
use super::stream_slot::{Lease, Output};
use super::video_contract::{PlaybackRoute, PreviewMode};
use super::video_probe::VideoProbe;

const REMUX_SOURCE_MAX: u64 = 1024 * 1024 * 1024;
pub(super) const LIVE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

pub fn select_route(probe: &VideoProbe, size: u64) -> PlaybackRoute {
    if probe.audio_only {
        return match (probe.container.as_str(), probe.audio_codec.as_deref()) {
            ("mp4", Some("aac" | "mp3" | "flac" | "opus")) | ("webm", Some("opus" | "vorbis")) => {
                PlaybackRoute::Direct
            }
            _ => PlaybackRoute::RemuxCache,
        };
    }
    if probe.pixel_format.as_deref() != Some("yuv420p")
        || probe.bit_depth != Some(8)
        || probe.width % 2 != 0
        || probe.height % 2 != 0
    {
        return PlaybackRoute::LiveStream;
    }
    let audio = probe.audio_codec.as_deref();
    let container = probe.container.as_str();
    let video = probe.video_codec.as_str();
    let silent = probe.audio_stream_index.is_none() && audio.is_none();
    if (container == "mp4"
        && matches!(video, "h264" | "vp9" | "av1")
        && (silent || matches!(audio, Some("aac" | "mp3" | "flac" | "opus"))))
        || (container == "webm"
            && matches!(video, "vp8" | "vp9" | "av1")
            && (silent || matches!(audio, Some("opus" | "vorbis"))))
    {
        PlaybackRoute::Direct
    } else if matches!(container, "mkv" | "mov") && video == "h264" && size <= REMUX_SOURCE_MAX {
        PlaybackRoute::RemuxCache
    } else {
        PlaybackRoute::LiveStream
    }
}

pub(super) fn normalized_start(requested: f64, duration_ms: Option<u64>) -> f64 {
    // Avoid asking the decoder to start at exact EOF. Normalize to integer milliseconds for URLs.
    let max = duration_ms.unwrap_or(0).saturating_sub(1);
    if !requested.is_finite() {
        return 0.0;
    }
    (requested.max(0.0) * 1000.0).round().min(max as f64) / 1000.0
}

pub(super) fn live_start(requested: f64, probe: &VideoProbe) -> f64 {
    if !probe.audio_only && probe.frame_count.is_some_and(|count| count <= 3) {
        // A seek can skip every picture even though the audio (or last frame's duration)
        // extends beyond that timestamp. Reopen the tiny video at its first frame.
        0.0
    } else {
        requested
    }
}

pub(super) fn input(path: &Path, seek: f64) -> io::Result<Vec<OsString>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "unsupported preview input");
    let (_, safe_args) = input_args(path).ok_or_else(invalid)?;
    let file_arg = local_file_arg(path).ok_or_else(invalid)?;
    let mut args = argv(&[
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-xerror",
        "-max_alloc",
        "134217728",
        "-filter_threads",
        "2",
        "-threads",
        "2",
    ]);
    args.extend(safe_args);
    if seek > 0.0 {
        args.extend(argv(&["-ss", &format!("{seek:.3}")]));
    }
    args.push("-i".into());
    args.push(file_arg);
    Ok(args)
}

pub(super) fn map_streams(args: &mut Vec<OsString>, probe: &VideoProbe, audio: bool, remux: bool) {
    args.extend(argv(&[
        "-map",
        &format!("0:{}", probe.stream_index),
        "-sn",
        "-dn",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
    ]));
    if let Some(index) = probe.audio_stream_index.filter(|_| audio) {
        args.extend(argv(&["-map", &format!("0:{index}")]));
        if remux && matches!(probe.audio_codec.as_deref(), Some("aac" | "mp3")) {
            args.extend(argv(&["-c:a", "copy"]));
            return;
        }
        args.extend(argv(&[
            "-c:a",
            if remux { "aac" } else { "libopus" },
            "-ac",
            "2",
            "-ar",
            "48000",
            "-b:a",
            "128k",
        ]));
    } else {
        args.push("-an".into());
    }
}

pub struct PlaybackPlan {
    pub route: PlaybackRoute,
    /// Output parameters; trusted input, seeking and final destination are supplied by the worker.
    pub args: Vec<OsString>,
}

pub fn plan(probe: &VideoProbe, size: u64, mode: PreviewMode) -> PlaybackPlan {
    let route = select_route(probe, size);
    let mut args = Vec::new();
    match route {
        PlaybackRoute::Direct => {}
        PlaybackRoute::RemuxCache if probe.audio_only => {
            super::remux::audio::finite_args(&mut args, probe)
        }
        PlaybackRoute::RemuxCache => remux_video_args(&mut args, probe),
        PlaybackRoute::LiveStream => args = live_video_args(probe, mode),
    }
    PlaybackPlan { route, args }
}

pub(super) fn remux_video_args(args: &mut Vec<OsString>, probe: &VideoProbe) {
    map_streams(args, probe, true, true);
    args.extend(argv(&["-threads", "2", "-c:v", "copy"]));
}

fn live_video_args(probe: &VideoProbe, mode: PreviewMode) -> Vec<OsString> {
    let (width, height, cap) = match mode {
        PreviewMode::Hover => (960, 540, 24),
        PreviewMode::Quicklook => (1920, 1080, 30),
    };
    let fit = format!("min(1,min({width}/iw,{height}/ih))");
    // Fit the actual rotated image before aligning to even dimensions. Do not upsample
    // frame rate: an fps resampler can drop the only frame of a short/static clip.
    let mut vf = format!(
        "scale=w='max(2,trunc(iw*{fit}))':h='max(2,trunc(ih*{fit}))',scale=trunc(iw/2)*2:trunc(ih/2)*2"
    );
    if probe.fps.is_none_or(|fps| fps > f64::from(cap)) {
        vf.push_str(&format!(",fps=fps={cap}:eof_action=pass"));
    }
    let fps = probe.fps.unwrap_or(f64::from(cap)).min(f64::from(cap));
    let mut args = Vec::new();
    map_streams(&mut args, probe, true, false);
    args.extend(argv(&[
        "-vf",
        &vf,
        "-threads:v",
        "2",
        "-c:v",
        "libvpx",
        "-pix_fmt",
        "yuv420p",
        "-deadline",
        "realtime",
        "-cpu-used",
        "6",
        "-lag-in-frames",
        "0",
        "-auto-alt-ref",
        "0",
        "-crf",
        "25",
        "-b:v",
        "2500k",
        "-maxrate",
        "5000k",
        "-bufsize",
        "5000k",
        "-g",
        &format!("{}", (fps * 0.5).round().max(1.0) as u32),
        "-force_key_frames",
        "expr:gte(t,n_forced*0.5)",
        "-live",
        "1",
        "-cluster_time_limit",
        "500",
        "-flush_packets",
        "1",
        "-f",
        "webm",
        "pipe:1",
    ]));
    args
}

pub(super) fn live(
    lease: &Lease,
    ffmpeg: &Path,
    path: &Path,
    probe: &VideoProbe,
    mode: PreviewMode,
    seek: f64,
    output: mpsc::Sender<Vec<u8>>,
) -> io::Result<()> {
    let mut args = input(path, seek)?;
    if mode == PreviewMode::Hover {
        args.extend(argv(&["-readrate", "1"]));
        // -readrate applies to the input and was appended after -i by `input`.
        let input = args.len() - 4;
        args[input..].rotate_right(2);
    }
    // Remux failures also arrive here, even when the initial plan was not a live stream.
    args.extend(live_video_args(probe, mode));
    let status = lease.run(ffmpeg, &args, LIVE_TIMEOUT, Output::Stream(&output))?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "live preview encode failed ({status})"
        )))
    }
}

pub(super) fn argv(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}
