// 职责：将受限 FFprobe JSON 和容器标识归一为明确的视频规格。
// 输入：有限的探测数据及已验证的本地原件路径（可选）。
// 输出：主视频流、主音频流及可安全分流的容器名称。
#[path = "video_probe_ebml.rs"]
mod ebml;

use std::path::Path;

use serde::Deserialize;

use super::VideoProbe;

#[derive(Deserialize)]
struct Output {
    streams: Vec<Stream>,
    format: Format,
}

#[derive(Deserialize)]
struct Stream {
    index: u32,
    codec_type: Option<String>,
    codec_name: Option<String>,
    pix_fmt: Option<String>,
    bits_per_raw_sample: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    nb_frames: Option<String>,
    duration: Option<String>,
    disposition: Option<Disposition>,
}

#[derive(Deserialize)]
struct Disposition {
    default: Option<u8>,
    attached_pic: Option<u8>,
}

#[derive(Deserialize)]
struct Format {
    format_name: String,
    duration: Option<String>,
    tags: Option<Tags>,
}

#[derive(Deserialize)]
struct Tags {
    major_brand: Option<String>,
}

pub(super) fn parse(json: &[u8], path: Option<&Path>) -> Option<VideoProbe> {
    if json.len() > 128 * 1024 {
        return None;
    }
    let output: Output = serde_json::from_slice(json).ok()?;
    let primary = |kind: &str| {
        output
            .streams
            .iter()
            .filter(|stream| {
                stream.codec_type.as_deref() == Some(kind)
                    && stream
                        .disposition
                        .as_ref()
                        .and_then(|value| value.attached_pic)
                        != Some(1)
            })
            .min_by_key(|stream| {
                (
                    stream.disposition.as_ref().and_then(|value| value.default) != Some(1),
                    stream.index,
                )
            })
    };
    let video = primary("video");
    let audio = primary("audio");
    let primary_stream = video.or(audio)?;
    let cover = if video.is_none() {
        output
            .streams
            .iter()
            .filter(|stream| {
                stream.codec_type.as_deref() == Some("video")
                    && stream
                        .disposition
                        .as_ref()
                        .and_then(|value| value.attached_pic)
                        == Some(1)
            })
            .map(|stream| stream.index)
            .min()
    } else {
        None
    };
    let pixel_format = video
        .and_then(|stream| stream.pix_fmt.clone())
        .filter(|value| token(value));
    let bit_depth = video
        .and_then(|stream| stream.bits_per_raw_sample.as_deref())
        .and_then(|bits| bits.parse::<u8>().ok())
        .filter(|bits| (1..=64).contains(bits))
        .or_else(|| pixel_format.as_deref().and_then(pixel_depth));
    let probe = VideoProbe {
        container: normalize(&output.format, path)?,
        audio_only: video.is_none(),
        cover_stream_index: cover,
        video_codec: video
            .and_then(|stream| stream.codec_name.clone())
            .unwrap_or_default(),
        pixel_format,
        bit_depth,
        width: video.and_then(|stream| stream.width).unwrap_or(0),
        height: video.and_then(|stream| stream.height).unwrap_or(0),
        fps: video.and_then(|stream| {
            fps(stream.avg_frame_rate.as_deref()).or_else(|| fps(stream.r_frame_rate.as_deref()))
        }),
        frame_count: video
            .and_then(|stream| stream.nb_frames.as_deref())
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|count| *count > 0),
        duration_ms: duration(output.format.duration.as_deref())
            .or_else(|| duration(primary_stream.duration.as_deref())),
        audio_codec: audio.map(|stream| {
            stream
                .codec_name
                .as_deref()
                .filter(|value| token(value))
                .unwrap_or("unknown")
                .to_owned()
        }),
        stream_index: primary_stream.index,
        audio_stream_index: audio.map(|stream| stream.index),
    };
    probe.valid().then_some(probe)
}

fn normalize(format: &Format, path: Option<&Path>) -> Option<String> {
    let family = format.format_name.as_str();
    let name = if family.split(',').any(|name| name == "mov") {
        match format
            .tags
            .as_ref()
            .and_then(|tags| tags.major_brand.as_deref())
            .map(str::trim)
        {
            Some("qt") => "mov",
            Some(
                "isom" | "iso2" | "iso3" | "iso4" | "iso5" | "iso6" | "iso7" | "iso8" | "iso9"
                | "mp41" | "mp42" | "avc1" | "M4V" | "dash" | "cmfc" | "cmfs",
            ) => "mp4",
            Some(brand) if brand.starts_with("3gp") || brand.starts_with("3g2") => "3gp",
            _ if !family.contains(',') => "mov",
            _ => "mov-family",
        }
    } else if family.split(',').any(|name| name == "matroska") {
        path.and_then(ebml::ebml_type)
            .unwrap_or(if family == "matroska" {
                "mkv"
            } else {
                "matroska"
            })
    } else {
        family
    };
    container_name(name).then(|| name.to_owned())
}

pub(super) fn container_name(value: &str) -> bool {
    matches!(
        value,
        "mp4"
            | "m4v"
            | "mov"
            | "mov-family"
            | "mkv"
            | "matroska"
            | "webm"
            | "3gp"
            | "avi"
            | "mpeg"
            | "mpegts"
            | "asf"
            | "flv"
            | "mxf"
    )
}

pub(super) fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'_')
}

fn pixel_depth(name: &str) -> Option<u8> {
    if matches!(
        name,
        "yuv420p"
            | "yuv422p"
            | "yuv444p"
            | "yuvj420p"
            | "yuvj422p"
            | "yuvj444p"
            | "nv12"
            | "nv21"
            | "yuyv422"
            | "uyvy422"
            | "rgb24"
            | "bgr24"
            | "rgba"
            | "bgra"
            | "gray"
            | "gbrp"
            | "gbrap"
            | "pal8"
            | "yuva420p"
            | "yuva422p"
            | "yuva444p"
    ) {
        return Some(8);
    }
    let trim = name
        .strip_suffix("le")
        .or_else(|| name.strip_suffix("be"))?;
    if matches!(trim, "p010" | "p210" | "p410" | "xv30") {
        return Some(10);
    }
    if matches!(trim, "p012" | "p212" | "p412" | "xv36") {
        return Some(12);
    }
    if matches!(
        trim,
        "p016" | "p216" | "p416" | "rgb48" | "bgr48" | "rgba64" | "bgra64"
    ) {
        return Some(16);
    }
    let planar = trim.rsplit_once('p').map(|(_, depth)| depth);
    let gray = trim
        .strip_prefix("gray")
        .map(|depth| depth.trim_start_matches('f'));
    planar
        .or(gray)?
        .parse::<u8>()
        .ok()
        .filter(|depth| matches!(depth, 9 | 10 | 12 | 14 | 16 | 32))
}

fn fps(value: Option<&str>) -> Option<f64> {
    let (numerator, denominator) = value?.split_once('/')?;
    let fps =
        f64::from(numerator.parse::<u32>().ok()?) / f64::from(denominator.parse::<u32>().ok()?);
    (fps.is_finite() && fps > 0.0).then_some(fps)
}

fn duration(value: Option<&str>) -> Option<u64> {
    let ms = (value?.parse::<f64>().ok()? * 1000.0).round();
    (ms.is_finite() && ms >= 0.0 && ms < u64::MAX as f64).then_some(ms as u64)
}
