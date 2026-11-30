// 职责：以现有 FFmpeg Job 和统一截止时刻生成有界音视频采样。
// 输入：已验证本地源、索引时长、可选 Sidecar 目录、阶段根和取消令牌。
// 输出：视频拼图、已验证音频切片或短音效本地分类信号。
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::Instant;

#[path = "payload_audio.rs"]
mod audio;
#[path = "payload_collage.rs"]
mod collage;
#[path = "payload_duration.rs"]
mod duration;

use crate::cancel::CancelToken;
use crate::media::probe::{input_args, local_file_arg, run_tool, MediaTools};
use crate::models::MediaType;

use super::{check, failed, staging, unsupported, Part, Payload, Prepared, Source, MAX_BYTES};
use crate::ai::transport::Failure;

const VIDEO_CAP: usize = MAX_BYTES / 3;
const SCALE: &str = "scale=w='max(1,trunc(iw*min(1,320/max(iw,ih))))':h='max(1,trunc(ih*min(1,320/max(iw,ih))))',setsar=1";

pub(super) fn prepare(
    source: &Source<'_>,
    deadline: Instant,
    cancel: &CancelToken,
) -> Result<Prepared, Failure> {
    let (_, input_opts) = input_args(source.path).ok_or_else(unsupported)?;
    let file = local_file_arg(source.path).ok_or_else(failed)?;
    let ffmpeg = MediaTools::discover_ffmpeg(source.sidecar_dir, cancel);
    check(deadline, cancel)?;
    if source.media_type == MediaType::Audio {
        let tools = || {
            eprintln!("[ai] Audio preflight requires FFmpeg and FFprobe");
            failed()
        };
        let ffmpeg = ffmpeg.ok_or_else(tools)?;
        let probe = MediaTools::discover_ffprobe(ffmpeg.parent(), cancel);
        check(deadline, cancel)?;
        return audio::prepare(
            source,
            &input_opts,
            &file,
            (&ffmpeg, &probe.ok_or_else(tools)?),
            deadline,
            cancel,
        );
    }
    let ffmpeg = ffmpeg.ok_or_else(unsupported)?;
    let duration = match source
        .duration_ms
        .and_then(|ms| u64::try_from(ms).ok())
        .filter(|&ms| ms > 0)
    {
        Some(ms) => ms,
        None => {
            let probe = MediaTools::discover_ffprobe(ffmpeg.parent(), cancel);
            check(deadline, cancel)?;
            duration::read(
                &probe.ok_or_else(unsupported)?,
                &file,
                &input_opts,
                deadline,
                cancel,
                false,
            )?
            .and_then(|metadata| metadata.video_duration())
            .ok_or_else(unsupported)?
        }
    };
    let mut parts = Vec::with_capacity(3);
    for pct in [15, 50, 85] {
        let mut args = input(&input_opts, &file, percent(duration, pct));
        args.extend(argv(&[
            "-map",
            "0:V:0",
            "-an",
            "-sn",
            "-dn",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-frames:v",
            "1",
            "-vf",
            SCALE,
            "-threads",
            "1",
            "-c:v",
            "mjpeg",
            "-q:v",
            "9",
            "-f",
            "image2pipe",
            "pipe:1",
        ]));
        parts.push(sample(
            &ffmpeg,
            &args,
            deadline,
            cancel,
            VIDEO_CAP,
            "image/jpeg",
        )?);
    }
    let collage = collage::combine(parts)?;
    staging::stage(source.stage_root, &collage)?;
    Ok(Prepared::Send(Payload {
        parts: vec![collage],
        media_type: MediaType::Video,
        video_duration_ms: Some(duration),
    }))
}

fn input(input_opts: &[OsString], file: &OsStr, offset: u64) -> Vec<OsString> {
    let mut args = argv(&[
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-xerror",
        "-max_alloc",
        "67108864",
        "-filter_threads",
        "1",
        "-threads",
        "1",
        "-max_pixels",
        "40000000",
    ]);
    args.extend(input_opts.iter().cloned());
    args.extend(argv(&["-ss", &time_arg(offset), "-i"]));
    args.push(file.to_owned());
    args
}

fn sample(
    ffmpeg: &Path,
    args: &[OsString],
    deadline: Instant,
    cancel: &CancelToken,
    cap: usize,
    mime: &'static str,
) -> Result<Part, Failure> {
    let bytes = run_tool(ffmpeg, args, check(deadline, cancel)?, cap, cancel);
    check(deadline, cancel)?;
    let bytes = bytes.ok_or_else(failed)?;
    let valid = match mime {
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9]),
        "audio/mpeg" => bytes.len() >= 4 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0,
        _ => false,
    };
    if !valid {
        return Err(failed());
    }
    Ok(Part { mime, bytes })
}

fn percent(duration_ms: u64, pct: u64) -> u64 {
    duration_ms.saturating_mul(pct) / 100
}

fn time_arg(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

fn argv(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_at_percentages() {
        assert_eq!(
            [15, 50, 85].map(|pct| percent(20_000, pct)),
            [3000, 10_000, 17_000]
        );
        assert_eq!(time_arg(5012), "5.012");
    }
}
