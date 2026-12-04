// 职责：声明本机媒体引擎的选择与诊断契约。
// 输入：受控工具枚举、固定健康检查与本机解析结果。
// 输出：只含诊断状态、版本、构建协议及路径的主窗口 DTO。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MediaToolKind {
    Ffmpeg,
    Ffprobe,
}

impl MediaToolKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Ffmpeg => "ffmpeg",
            Self::Ffprobe => "ffprobe",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MediaEngineSource {
    Bundled,
    Custom,
    Path,
    None,
}

#[derive(Debug, Clone, Copy, Serialize, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MediaToolFailure {
    Missing,
    PermissionDenied,
    TimedOut,
    InvalidExecutable,
    IncompatibleProtocol,
    Cancelled,
    InvalidConfiguration,
}

impl MediaToolFailure {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Missing => "文件缺失；请恢复侧车或选择可信的本机工具。",
            Self::PermissionDenied => "执行或读取被拒绝；请检查权限及杀毒软件的拦截记录。",
            Self::TimedOut => "执行超时，已停止探测进程。",
            Self::InvalidExecutable => "无法执行或版本标识不符；请检查工具名称、架构及完整性。",
            Self::IncompatibleProtocol => {
                "此构建不支持 fd 输入协议，无法安全读取已验证的素材句柄。"
            }
            Self::Cancelled => "探测已取消。",
            Self::InvalidConfiguration => "无法读取自定义工具配置；可恢复内置侧车后重新选择。",
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct MediaToolHealth {
    pub source: MediaEngineSource,
    pub path: Option<String>,
    pub version: Option<String>,
    pub license: Option<String>,
    pub available: bool,
    pub fd_protocol: bool,
    pub failure: Option<MediaToolFailure>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct MediaEngineHealth {
    pub ready: bool,
    pub ffmpeg: MediaToolHealth,
    pub ffprobe: MediaToolHealth,
    pub message: String,
}
