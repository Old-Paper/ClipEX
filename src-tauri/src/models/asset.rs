// 职责：声明共享资产记录、备注、卡片视图与资源档位。
// 输入：数据库列语义与 WebView 资源档位契约。
// 输出：供 Rust 和 ts-rs 使用的资产相关类型。
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ts_rs::TS;

/// 扩展载荷：持久化为 JSON 对象，未知键原样保留。
pub type ExtraJson = Map<String, Value>;

/// media_meta.media_type 的枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MediaType {
    Image,
    Video,
    Audio,
    Other,
}

/// media_meta.thumb_status 的枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ThumbStatus {
    Pending,
    Ready,
    Failed,
    Unsupported,
}

/// 便携 asset 记录。size_bytes 以十进制字符串跨 IPC，时间为 UTC Unix 毫秒。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Asset {
    pub asset_id: String,
    #[serde(with = "crate::serde_ext::size_string")]
    #[ts(type = "string")]
    pub size_bytes: i64,
    pub fingerprint: String,
    pub rating: u8,
    #[ts(type = "number")]
    pub updated_at: i64,
    pub device_id: String,
    #[ts(type = "Record<string, unknown>")]
    pub extra_json: ExtraJson,
}

/// 便携 note 记录（本地 note_row 不出 Rust）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Note {
    pub asset_id: String,
    pub body: String,
    #[ts(type = "number")]
    pub updated_at: i64,
    pub device_id: String,
    #[ts(type = "Record<string, unknown>")]
    pub extra_json: ExtraJson,
}

/// 素材卡片聚合视图（assets LEFT JOIN locations/media_meta + 非空备注 EXISTS）。
/// 补充格式角标 `ext`、缩略图状态 `thumb_status` 及可空十进制字符串 `size_bytes`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AssetCardView {
    pub asset_id: String,
    pub rating: u8,
    pub file_name: Option<String>,
    pub media_type: Option<MediaType>,
    /// 小写无点扩展名；无探测记录时为 null，无扩展名时为空串。
    pub ext: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    #[ts(type = "number | null")]
    pub duration_ms: Option<i64>,
    /// 无探测记录时为 null，前端按 pending 渲染占位。
    pub thumb_status: Option<ThumbStatus>,
    /// 仅 thumb_status = ready 且有路径时返回。
    pub thumb_rel_path: Option<String>,
    pub has_note: bool,
    pub size_bytes: Option<String>,
    pub copyright_status: Option<super::CopyrightStatus>,
    pub copyright_status_manual: Option<super::CopyrightStatus>,
    pub copyright_source: Option<String>,
}

/// WebView 内存档位：1 GiB / 2 GiB / 不限制。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemoryTier {
    #[default]
    OneGib,
    TwoGib,
    Unlimited,
}
