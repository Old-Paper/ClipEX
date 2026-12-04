// 职责：定义素材详情、备注保存回执、标签计数和 CIELAB 坐标。
// 输入：本地索引与阶段 2 元数据契约。
// 输出：serde IPC 类型和 ts-rs 共享声明。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::AssetCardView;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct LabColor {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AssetDetail {
    pub card: AssetCardView,
    /// Last indexed path for display only; may be offline or absent.
    pub abs_path: Option<String>,
    pub size_bytes: String,
    pub video_codec: Option<String>,
    pub note_body: String,
    #[ts(type = "number | null")]
    pub note_updated_at: Option<i64>,
    pub tags: Vec<String>,
    pub colors: Vec<LabColor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NoteSaveResult {
    #[ts(type = "number")]
    pub updated_at: i64,
    pub has_note: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum NoteWriteResult {
    Saved(NoteSaveResult),
    Conflict {
        body: String,
        #[ts(type = "number | null")]
        updated_at: Option<i64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TagSummary {
    pub tag: String,
    pub asset_count: u32,
}
