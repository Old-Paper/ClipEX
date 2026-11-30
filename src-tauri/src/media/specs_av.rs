// 职责：复用预览探测，补充主音频流规格及片头综合响度。
// 输入：仅后端已校验的原件、原件戳及已配置 Sidecar 目录。
// 输出：音视频规格及允许缓存标志；不生成媒体文件。
use std::{
    ffi::OsString,
    path::Path,
    time::{Duration, Instant},
};

#[path = "specs_av_metadata.rs"]
mod metadata;
use metadata::{lossless, Probe};
use uuid::Uuid;

use crate::media::{
    probe::{input_args, local_file_arg, run_tool, MediaTools},
    proxy_cache::ProxyCache,
    video_probe::{probe_cached, SourceStamp},
};
use crate::{
    cancel::CancelToken,
    models::{AssetMediaSpecs, AudioStreamSpecs},
};

pub(super) fn audio(
    path: &Path,
    stamp: SourceStamp,
    sidecar: Option<&Path>,
    ext: &str,
) -> Option<(AssetMediaSpecs, bool)> {
    let cancel = CancelToken::new();
    let data = stream_metadata(path, sidecar, "a", &cancel)?;
    let stream = data
        .streams
        .iter()
        .filter(|stream| stream.index.is_some())
        .max_by_key(|stream| (stream.default(), std::cmp::Reverse(stream.index)))?;
    let (integrated_lufs, cacheable) = loudness(path, sidecar, stream.index?, &cancel);
    let audio = stream.specs(integrated_lufs);
    Some((
        AssetMediaSpecs::Audio {
            file_size: stamp.file_size,
            modified_at_ms: stamp.mtime_ms,
            container: Some(ext.to_owned()),
            audio_codec: audio.audio_codec,
            lossless: audio.lossless,
            sample_rate: audio.sample_rate,
            channels: audio.channels,
            channel_layout: audio.channel_layout,
            bit_depth: audio.bit_depth,
            bitrate: audio
                .bitrate
                .or_else(|| data.format.as_ref()?.bit_rate.as_u64()),
            duration_ms: stream
                .duration
                .milliseconds()
                .or_else(|| data.format.as_ref()?.duration.milliseconds()),
            integrated_lufs,
        },
        cacheable,
    ))
}

pub(super) fn video(
    cache: &ProxyCache,
    id: Uuid,
    path: &Path,
    stamp: SourceStamp,
    sidecar: Option<&Path>,
) -> Option<(AssetMediaSpecs, bool)> {
    let cancel = CancelToken::new();
    let video = probe_cached(cache, id, path, stamp, sidecar, &cancel)?;
    let (audio, cacheable) = if let Some(index) = video.audio_stream_index {
        let data = stream_metadata(path, sidecar, &index.to_string(), &cancel);
        let stream = data
            .as_ref()
            .and_then(|data| data.streams.iter().find(|s| s.index == Some(index)));
        let (lufs, metered) = loudness(path, sidecar, index, &cancel);
        let audio = stream
            .map(|stream| stream.specs(lufs))
            .unwrap_or_else(|| AudioStreamSpecs {
                lossless: video.audio_codec.as_deref().and_then(lossless),
                audio_codec: video.audio_codec.clone(),
                sample_rate: None,
                channels: None,
                channel_layout: None,
                bit_depth: None,
                bitrate: None,
                integrated_lufs: lufs,
            });
        (Some(audio), stream.is_some() && metered)
    } else {
        (None, true)
    };
    Some((
        AssetMediaSpecs::Video {
            file_size: stamp.file_size,
            modified_at_ms: stamp.mtime_ms,
            container: Some(video.container),
            video_codec: Some(video.video_codec),
            bit_depth: video.bit_depth,
            width: video.width,
            height: video.height,
            fps: video.fps,
            aspect_ratio: aspect_ratio(video.width, video.height),
            chroma: video
                .pixel_format
                .as_deref()
                .and_then(chroma)
                .map(str::to_owned),
            pixel_format: video.pixel_format,
            bitrate: None,
            duration_ms: video.duration_ms,
            audio,
        },
        cacheable,
    ))
}

fn stream_metadata(
    path: &Path,
    sidecar: Option<&Path>,
    selector: &str,
    cancel: &CancelToken,
) -> Option<Probe> {
    let (_, input) = input_args(path)?;
    let executable = MediaTools::discover_ffprobe(sidecar, cancel)?;
    let mut args = argv(&["-v", "error", "-max_alloc", "67108864", "-threads", "1"]);
    args.extend(input);
    args.extend(argv(&[
        "-select_streams",
        selector,
        "-show_entries",
        concat!(
            "stream=index,codec_name,sample_rate,channels,channel_layout,bit_rate,",
            "bits_per_sample,bits_per_raw_sample,duration:stream_disposition=default:",
            "format=duration,bit_rate"
        ),
        "-of",
        "json",
        "-i",
    ]));
    args.push(local_file_arg(path)?);
    let bytes = run_tool(
        &executable,
        &args,
        Duration::from_secs(5),
        64 * 1024,
        cancel,
    )?;
    let result: Probe = serde_json::from_slice(&bytes).ok()?;
    (result.streams.len() <= 64).then_some(result)
}

fn loudness(
    path: &Path,
    sidecar: Option<&Path>,
    index: u32,
    cancel: &CancelToken,
) -> (Option<f64>, bool) {
    // Include validation/discovery in the same deadline as the actual meter subprocess.
    const LIMIT: Duration = Duration::from_secs(8);
    let started = Instant::now();
    let Some(executable) = MediaTools::discover_ffmpeg(sidecar, cancel) else {
        return (None, false);
    };
    let Some((_, input)) = input_args(path) else {
        return (None, false);
    };
    let Some(local) = local_file_arg(path) else {
        return (None, false);
    };
    let mut args = argv(&[
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-max_alloc",
        "67108864",
        "-filter_threads",
        "1",
        "-threads",
        "1",
        "-vn",
        "-sn",
        "-dn",
        "-t",
        "90",
    ]);
    args.extend(input);
    args.push("-i".into());
    args.push(local);
    args.extend(argv(&[
        "-map",
        &format!("0:{index}"),
        "-acodec",
        "pcm_s16le",
        "-threads",
        "1",
        "-af",
        "atrim=duration=90,ebur128=metadata=1,ametadata=print:key=lavfi.r128.I:file=-",
        "-f",
        "null",
        "-",
    ]));
    let remaining = LIMIT.saturating_sub(started.elapsed());
    let Some(bytes) = run_tool(&executable, &args, remaining, 128 * 1024, cancel) else {
        return (None, false);
    };
    let value = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| {
            text.lines()
                .rev()
                .find_map(|line| line.strip_prefix("lavfi.r128.I="))
        })
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > -70.0 && *value <= 10.0);
    // The default meter sentinel (-70 LUFS) also covers silence and clips shorter than a full block.
    (value, true)
}

fn aspect_ratio(width: u32, height: u32) -> Option<String> {
    if width == 0 || height == 0 {
        return None;
    }
    let (mut a, mut b) = (width, height);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Some(format!("{}:{}", width / a, height / a))
}

fn chroma(format: &str) -> Option<&'static str> {
    for (token, value) in [
        ("420", "4:2:0"),
        ("422", "4:2:2"),
        ("444", "4:4:4"),
        ("440", "4:4:0"),
        ("411", "4:1:1"),
        ("410", "4:1:0"),
    ] {
        if format.contains(token) {
            return Some(value);
        }
    }
    match format {
        "nv12" | "nv21" | "p010le" | "p010be" | "p016le" | "p016be" => Some("4:2:0"),
        "yuyv422" | "uyvy422" | "nv16" | "p210le" | "p210be" => Some("4:2:2"),
        _ => None,
    }
}

fn argv(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}
