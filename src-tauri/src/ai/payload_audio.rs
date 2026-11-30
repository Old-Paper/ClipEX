// 职责：确认音频源可解码，并实测暂存的 MP3 切片后决定是否送检。
// 输入：已验证的本地音频、受限 FFmpeg/FFprobe、截止时间与取消令牌。
// 输出：已验证的音频载荷、短音效本地分类信号，或可重试的脱敏错误。
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::Instant;

use crate::cancel::CancelToken;
use crate::media::probe::{input_args, local_file_arg};
use crate::models::MediaType;

use super::super::{failed, staging, Failure, Payload, Prepared, Source, MAX_BYTES};
use super::{argv, duration, input, sample, time_arg};

const AUDIO_CLIP_MS: u64 = 25_000;
const SHORT_AUDIO_THRESHOLD_MS: u64 = 1_000;

pub(super) fn prepare(
    source: &Source<'_>,
    input_opts: &[OsString],
    file: &OsStr,
    tools: (&Path, &Path),
    deadline: Instant,
    cancel: &CancelToken,
) -> Result<Prepared, Failure> {
    let (ffmpeg, probe) = tools;
    let source_duration = duration::read(probe, file, input_opts, deadline, cancel, true)?
        .and_then(|metadata| metadata.audio_duration())
        .ok_or_else(|| rejected("source audio stream missing or invalid"))?;
    let offset = source_duration.map(audio_offset).unwrap_or(0);
    let mut args = input(input_opts, file, offset);
    args.extend(argv(&[
        "-map",
        "0:a:0",
        "-vn",
        "-sn",
        "-dn",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-t",
        // MP3 delay and whole-frame padding still fit within 25 seconds.
        &time_arg(AUDIO_CLIP_MS - 100),
        "-ac",
        "1",
        "-ar",
        "24000",
        "-threads",
        "1",
        "-c:a",
        "libmp3lame",
        "-b:a",
        "48k",
        "-write_xing",
        "0",
        "-id3v2_version",
        "0",
        "-f",
        "mp3",
        "pipe:1",
    ]));
    let part = sample(ffmpeg, &args, deadline, cancel, MAX_BYTES, "audio/mpeg")
        .inspect_err(|error| eprintln!("[ai] Audio transcode failed: {}", error.code))?;
    let staged = staging::stage(source.stage_root, &part)
        .inspect_err(|error| eprintln!("[ai] Audio staging failed: {}", error.code))?;
    let (_, opts) = input_args(&staged.path).ok_or_else(failed)?;
    let file = local_file_arg(&staged.path).ok_or_else(failed)?;
    let clip_duration = duration::read(probe, &file, &opts, deadline, cancel, true)?
        .and_then(|metadata| {
            metadata
                .audio_duration()
                .and_then(|ms| ms.or(metadata.format_duration()))
        })
        .ok_or_else(|| rejected("encoded audio has no positive duration"))?;
    if is_short(source_duration, clip_duration) {
        return Ok(Prepared::ShortAudio);
    }
    Ok(Prepared::Send(Payload {
        parts: vec![part],
        media_type: MediaType::Audio,
        video_duration_ms: None,
    }))
}

fn rejected(reason: &str) -> Failure {
    eprintln!("[ai] Audio preflight rejected: {reason}");
    failed()
}

fn audio_offset(duration_ms: u64) -> u64 {
    super::percent(duration_ms, 15).min(duration_ms.saturating_sub(AUDIO_CLIP_MS))
}

fn is_short(source_ms: Option<u64>, clip_ms: u64) -> bool {
    // MP3 padding may round up a short source. With no stream duration, trust the
    // measured slice, which was taken from the start of the first audio stream.
    source_ms.unwrap_or(clip_ms).min(clip_ms) < SHORT_AUDIO_THRESHOLD_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_audio_threshold_uses_source_or_validated_clip() {
        assert!(is_short(Some(400), 456));
        assert!(is_short(Some(999), 1056));
        assert!(!is_short(Some(1000), 1056));
        assert!(is_short(Some(4000), 999));
        assert!(is_short(None, 999));
        assert!(!is_short(None, 1000));
    }

    #[test]
    fn audio_offset_avoids_clip_overflow() {
        assert_eq!(audio_offset(20_000), 0);
        assert_eq!(audio_offset(26_000), 1000);
        assert_eq!(audio_offset(100_000), 15_000);
    }
}
