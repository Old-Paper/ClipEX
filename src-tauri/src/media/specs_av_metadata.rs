// 职责：校验 FFprobe 音频流和容器元数据。
// 输入：已限长的音频流 JSON 和可用响度。
// 输出：类型化音频规格和受限数值。
use crate::models::AudioStreamSpecs;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Probe {
    #[serde(default)]
    pub(super) streams: Vec<Stream>,
    pub(super) format: Option<Format>,
}

#[derive(Deserialize)]
pub(super) struct Format {
    #[serde(default)]
    pub(super) duration: Numeric,
    #[serde(default)]
    pub(super) bit_rate: Numeric,
}

#[derive(Deserialize)]
pub(super) struct Stream {
    pub(super) index: Option<u32>,
    codec_name: Option<String>,
    channels: Option<u32>,
    channel_layout: Option<String>,
    #[serde(default)]
    sample_rate: Numeric,
    #[serde(default)]
    pub(super) bit_rate: Numeric,
    #[serde(default)]
    bits_per_sample: Numeric,
    #[serde(default)]
    bits_per_raw_sample: Numeric,
    #[serde(default)]
    pub(super) duration: Numeric,
    disposition: Option<Disposition>,
}

#[derive(Deserialize)]
struct Disposition {
    #[serde(default)]
    default: u8,
}

#[derive(Default, Deserialize)]
#[serde(untagged)]
pub(super) enum Numeric {
    Number(u64),
    Text(String),
    #[default]
    Missing,
}

impl Numeric {
    pub(super) fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(n) => Some(*n),
            Self::Text(s) => s.parse().ok(),
            Self::Missing => None,
        }
        .filter(|n| (1..=1_u64 << 53).contains(n))
    }

    pub(super) fn milliseconds(&self) -> Option<u64> {
        let seconds = match self {
            Self::Number(n) => *n as f64,
            Self::Text(s) => s.parse().ok()?,
            Self::Missing => return None,
        };
        let ms = seconds * 1000.0;
        (ms.is_finite() && (0.0..=(1_u64 << 53) as f64).contains(&ms)).then(|| ms.round() as u64)
    }
}

impl Stream {
    pub(super) fn default(&self) -> bool {
        self.disposition.as_ref().is_some_and(|d| d.default == 1)
    }

    pub(super) fn specs(&self, integrated_lufs: Option<f64>) -> AudioStreamSpecs {
        let audio_codec = bounded_label(self.codec_name.as_deref());
        let lossless = audio_codec.as_deref().and_then(lossless);
        let bit_depth = self
            .bits_per_raw_sample
            .as_u64()
            .or_else(|| self.bits_per_sample.as_u64())
            .filter(|n| *n <= 64)
            .map(|n| n as u8);
        AudioStreamSpecs {
            audio_codec,
            lossless,
            bit_depth,
            integrated_lufs,
            sample_rate: self
                .sample_rate
                .as_u64()
                .and_then(|n| u32::try_from(n).ok()),
            channels: self.channels.filter(|n| *n > 0),
            channel_layout: bounded_label(self.channel_layout.as_deref()),
            bitrate: self.bit_rate.as_u64(),
        }
    }
}

fn bounded_label(label: Option<&str>) -> Option<String> {
    label
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 96
                && *s != "unknown"
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._() +-".contains(&b))
        })
        .map(str::to_owned)
}

pub(super) fn lossless(codec: &str) -> Option<bool> {
    if codec.starts_with("pcm_") {
        return Some(!matches!(codec, "pcm_mulaw" | "pcm_alaw" | "pcm_vidc"));
    }
    match codec {
        "flac" | "alac" | "wavpack" | "ape" | "truehd" | "mlp" | "wmalossless" => Some(true),
        "mp3" | "mp2" | "mp1" | "aac" | "aac_latm" | "vorbis" | "opus" | "ac3" | "eac3"
        | "wmav1" | "wmav2" | "wmapro" => Some(false),
        _ if codec.starts_with("adpcm_") => Some(false),
        _ => None,
    }
}
