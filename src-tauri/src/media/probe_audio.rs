// 职责：离线生成静态音频波形图，不读取或缓存原始音频到应用堆。
// 输入：经扫描验证的绝对音频路径、媒体工具、取消令牌。
// 输出：音频时长与 320×180 WebP 字节，或可安全降级的状态。
use std::{fs::File, io::Cursor, path::Path};

use image::{codecs::webp::WebPEncoder, ImageFormat, ImageReader, Limits};

use crate::{
    cancel::CancelToken,
    models::{MediaType, ThumbStatus},
};

use super::{
    process::{run_source, MediaTools, RENDER_TIMEOUT},
    tool_output,
    video::{argv, fd_input, input_args, read_stream},
    BackgroundProbeError, ProbeResult,
};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
pub(in crate::media) const MAX_WAVEFORM_SECONDS: i64 = 7200;
const PIPE_BYTES: usize = 1024 * 1024;

pub(super) fn thumbnail(
    path: &Path,
    source: &File,
    tools: &MediaTools,
    result: &mut ProbeResult,
    cancel: &CancelToken,
    retry: &mut Option<BackgroundProbeError>,
) -> Option<Vec<u8>> {
    result.thumb_status = ThumbStatus::Pending;
    if !tools.can_render_audio() {
        // Retain duration when FFprobe is available even if waveform rendering must wait.
        let _ = read_stream(path, source, MediaType::Audio, tools, result, cancel, retry);
        return None;
    }
    // Keep this state if probing, decoding, encoding, or publishing the cache entry fails.
    result.thumb_status = ThumbStatus::Failed;
    read_stream(path, source, MediaType::Audio, tools, result, cancel, retry)?;
    let ffmpeg = tools.ffmpeg.as_ref()?;
    // Do not show a partial waveform against a known longer playback duration.
    if result
        .duration_ms
        .is_some_and(|ms| ms > MAX_WAVEFORM_SECONDS * 1000)
    {
        return None;
    }
    let (format, _) = input_args(path)?;
    let mut args = argv(&[
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-xerror",
        "-max_alloc",
        "67108864",
        "-filter_complex_threads",
        "1",
        "-threads",
        "1",
    ]);
    args.extend(fd_input(format));
    args.push("-i".into());
    args.push("fd:".into());
    // showwavespic accumulates samples until EOF; downmix and downsample first.
    // The sample-count cap also bounds clips with absent or irregular timestamps.
    let rate = match result.duration_ms {
        Some(ms) if ms < 1_000 => 8_000,
        Some(ms) if ms < 60_000 => 4_000,
        _ => 1_000,
    };
    let max_samples = rate * MAX_WAVEFORM_SECONDS;
    let filter = format!(
        "[0:a:0]aformat=channel_layouts=mono,aresample={rate},\
         atrim=end_sample={max_samples},asetnsamples=n=4096:p=0,\
         showwavespic=s={WIDTH}x{HEIGHT}:colors=0x38bdf8:scale=sqrt[wave]"
    );
    args.extend(argv(&[
        "-filter_complex",
        &filter,
        "-map",
        "[wave]",
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-pix_fmt",
        "rgba",
        "-threads",
        "1",
        "-f",
        "image2pipe",
        "pipe:1",
    ]));
    let png = tool_output(
        run_source(ffmpeg, &args, RENDER_TIMEOUT, PIPE_BYTES, cancel, source),
        retry,
    )?;
    let webp = encode_waveform(&png, cancel)?;
    result.width = Some(WIDTH);
    result.height = Some(HEIGHT);
    Some(webp)
}

fn encode_waveform(png: &[u8], cancel: &CancelToken) -> Option<Vec<u8>> {
    let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(WIDTH);
    limits.max_image_height = Some(HEIGHT);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_rgba8();
    if image.dimensions() != (WIDTH, HEIGHT) || cancel.is_cancelled() {
        return None;
    }
    let mut bytes = Vec::new();
    WebPEncoder::new_lossless(&mut bytes)
        .encode(
            image.as_raw(),
            WIDTH,
            HEIGHT,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_ffmpeg_leaves_audio_pending_without_a_cache_entry() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("thumbs");
        let path = temp.path().join("sound.wav");
        std::fs::write(&path, b"fixture with no media tools").unwrap();
        let result = super::super::probe(
            &path,
            "abcd1234-1234-1234-1234-123456789abc",
            &cache,
            MediaType::Audio,
            "wav",
            &MediaTools::default(),
            &CancelToken::new(),
        );
        assert_eq!(result.thumb_status, ThumbStatus::Pending);
        assert_eq!(
            (result.width, result.height, result.thumb_rel_path),
            (None, None, None)
        );
        assert!(!cache.exists());
    }
}
