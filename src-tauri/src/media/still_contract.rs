// 职责：定义静帧代理档位、跨进程退出状态和主窗口回执。
// 输入：用户指定素材的预览意图，以及隔离解码结果。
// 输出：固定档位与无本地路径的结构化响应。
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::models::IpcError;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct StillPreview {
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StillTier {
    Thumb,
    Display,
}

impl StillTier {
    pub fn edge(self) -> u32 {
        match self {
            Self::Thumb => 360,
            Self::Display => 2048,
        }
    }

    pub(super) fn variant(self) -> u64 {
        // Separate namespace and independent generator revision (1).
        0x5374_0001_0000_0000 | u64::from(self.edge())
    }

    pub(super) fn reservation(self) -> u64 {
        4 * u64::from(self.edge()).pow(2) + 64 * 1024
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StillError {
    TooLarge,
    Decode,
    Unavailable,
    Busy,
    TimedOut,
}

impl StillError {
    pub(super) fn exit_code(self) -> i32 {
        match self {
            Self::TooLarge => 11,
            Self::Decode => 12,
            Self::Unavailable => 13,
            Self::Busy => 14,
            Self::TimedOut => 15,
        }
    }

    pub(super) fn from_exit(code: Option<i32>) -> Self {
        match code {
            Some(11) => Self::TooLarge,
            Some(13) => Self::Unavailable,
            Some(14) => Self::Busy,
            Some(15) => Self::TimedOut,
            _ => Self::Decode,
        }
    }
}

impl From<StillError> for IpcError {
    fn from(error: StillError) -> Self {
        let (code, message) = match error {
            StillError::TooLarge => ("still_too_large", "文件分辨率超过安全预览上限"),
            StillError::Decode => ("still_decode", "无法解码该损坏/不兼容文件"),
            StillError::Unavailable => ("still_unavailable", "素材离线或静帧预览暂不可用"),
            StillError::TimedOut => ("still_timed_out", "静帧预览超时，请稍后重试"),
            StillError::Busy => ("still_busy", "静帧预览繁忙，请稍后重试"),
        };
        Self::new(code, message)
    }
}

pub(crate) fn canonical_id(text: &str) -> Option<Uuid> {
    let id = Uuid::parse_str(text).ok()?;
    (!id.is_nil() && id.to_string() == text).then_some(id)
}

pub fn is_still(ext: &str) -> bool {
    matches!(ext, "psd" | "exr")
}
