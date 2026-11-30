// 职责：用现有受限 FFprobe 读取视频时长，或验证首个音频流及其时长。
// 输入：已验证的工具路径、固定本地容器参数、总截止时刻和取消令牌。
// 输出：探测到的毫秒时长与音频流信息，不向服务端发送探测原文。
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::cancel::CancelToken;
use crate::media::probe::run_tool;

use super::super::{check, Failure};

pub(super) fn read(
    probe: &Path,
    file: &OsStr,
    input_opts: &[OsString],
    deadline: Instant,
    cancel: &CancelToken,
    audio: bool,
) -> Result<Option<Probe>, Failure> {
    let mut args = super::argv(&["-v", "error", "-max_alloc", "67108864"]);
    args.extend(input_opts.iter().cloned());
    if audio {
        args.extend(super::argv(&["-select_streams", "a:0"]));
    }
    args.extend(super::argv(&[
        "-show_entries",
        "format=duration:stream=duration,codec_name,sample_rate,channels",
        "-of",
        "json",
        "-i",
    ]));
    args.push(file.to_owned());
    let output = run_tool(
        probe,
        &args,
        check(deadline, cancel)?.min(Duration::from_secs(3)),
        16 * 1024,
        cancel,
    );
    check(deadline, cancel)?;
    Ok(output.and_then(|out| serde_json::from_slice(&out).ok()))
}

#[derive(Deserialize)]
pub(super) struct Probe {
    format: Option<MediaTime>,
    #[serde(default)]
    streams: Vec<Stream>,
}

#[derive(Deserialize)]
struct MediaTime {
    duration: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    duration: Option<String>,
    codec_name: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
}

impl Probe {
    pub(super) fn video_duration(&self) -> Option<u64> {
        self.format_duration().or_else(|| {
            self.streams
                .iter()
                .filter_map(|stream| milliseconds(stream.duration.as_deref()))
                .max()
        })
    }

    /// `read(..., true)` selects the same first audio stream as FFmpeg's `-map 0:a:0`.
    pub(super) fn audio_duration(&self) -> Option<Option<u64>> {
        let stream = self.streams.first()?;
        let rate = stream.sample_rate.as_deref()?.parse::<u32>().ok()?;
        let codec = stream.codec_name.as_deref()?;
        if rate == 0 || stream.channels.unwrap_or(0) == 0 || codec.is_empty() || codec == "unknown"
        {
            return None;
        }
        Some(milliseconds(stream.duration.as_deref()))
    }

    pub(super) fn format_duration(&self) -> Option<u64> {
        milliseconds(self.format.as_ref()?.duration.as_deref())
    }
}

fn milliseconds(value: Option<&str>) -> Option<u64> {
    let ms = (value?.parse::<f64>().ok()? * 1000.0).floor();
    (ms.is_finite() && ms >= 1.0 && ms < i64::MAX as f64).then_some(ms as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_is_positive_finite_and_prefers_container_time() {
        let parse = |json: &str| {
            serde_json::from_str::<Probe>(json)
                .unwrap()
                .video_duration()
        };
        assert_eq!(
            parse(r#"{"format":{"duration":"3.004"},"streams":[{"duration":"9"}]}"#),
            Some(3004)
        );
        assert_eq!(
            parse(
                r#"{"format":{"duration":"N/A"},"streams":[{"duration":"2.2"},{"duration":"NaN"}]}"#
            ),
            Some(2200)
        );
        assert_eq!(parse(r#"{"format":{"duration":"-1"}}"#), None);
    }

    #[test]
    fn container_time_alone_cannot_validate_an_audio_stream() {
        let parse = |json: &str| {
            serde_json::from_str::<Probe>(json)
                .unwrap()
                .audio_duration()
        };
        assert_eq!(parse(r#"{"format":{"duration":"5"},"streams":[]}"#), None);
        assert_eq!(
            parse(r#"{"streams":[{"codec_name":"vorbis","sample_rate":"0","channels":1}]}"#),
            None
        );
        assert_eq!(
            parse(r#"{"streams":[{"codec_name":"vorbis","sample_rate":"48000","channels":1}]}"#),
            Some(None)
        );
    }
}
