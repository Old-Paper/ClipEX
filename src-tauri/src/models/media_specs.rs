// 职责：声明详情栏读取的素材规格契约。
// 输入：原件文件戳、只读媒体探测及头部读取结果。
// 输出：带种类判别、可空未知字段的 IPC 与 TS 类型。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AudioStreamSpecs {
    pub audio_codec: Option<String>,
    pub lossless: Option<bool>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub channel_layout: Option<String>,
    pub bit_depth: Option<u8>,
    #[ts(type = "number | null")]
    pub bitrate: Option<u64>,
    pub integrated_lufs: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AssetMediaSpecs {
    Video {
        #[ts(type = "number")]
        file_size: u64,
        #[ts(type = "number")]
        modified_at_ms: i64,
        container: Option<String>,
        video_codec: Option<String>,
        pixel_format: Option<String>,
        bit_depth: Option<u8>,
        width: u32,
        height: u32,
        fps: Option<f64>,
        aspect_ratio: Option<String>,
        chroma: Option<String>,
        #[ts(type = "number | null")]
        bitrate: Option<u64>,
        #[ts(type = "number | null")]
        duration_ms: Option<u64>,
        audio: Option<AudioStreamSpecs>,
    },
    Audio {
        #[ts(type = "number")]
        file_size: u64,
        #[ts(type = "number")]
        modified_at_ms: i64,
        container: Option<String>,
        audio_codec: Option<String>,
        lossless: Option<bool>,
        sample_rate: Option<u32>,
        channels: Option<u32>,
        channel_layout: Option<String>,
        bit_depth: Option<u8>,
        #[ts(type = "number | null")]
        bitrate: Option<u64>,
        #[ts(type = "number | null")]
        duration_ms: Option<u64>,
        integrated_lufs: Option<f64>,
    },
    Image {
        #[ts(type = "number")]
        file_size: u64,
        #[ts(type = "number")]
        modified_at_ms: i64,
        format: String,
        width: u32,
        height: u32,
        bit_depth: Option<u8>,
        color_space: Option<String>,
        has_alpha: Option<bool>,
    },
    Psd {
        #[ts(type = "number")]
        file_size: u64,
        #[ts(type = "number")]
        modified_at_ms: i64,
        width: u32,
        height: u32,
        bit_depth: Option<u8>,
        color_mode: Option<String>,
        layers: Option<u32>,
        has_alpha: Option<bool>,
    },
    Exr {
        #[ts(type = "number")]
        file_size: u64,
        #[ts(type = "number")]
        modified_at_ms: i64,
        width: u32,
        height: u32,
        bit_depth: Option<u8>,
        compression: Option<String>,
        channels: Vec<String>,
        color_space: Option<String>,
        has_alpha: Option<bool>,
    },
    Other {
        #[ts(type = "number")]
        file_size: u64,
        #[ts(type = "number")]
        modified_at_ms: i64,
    },
}
