// 职责：定义文件夹变更与应用回收站的类型化返回值。
// 输入：目录服务的相对路径、回收条目身份与结果摘要。
// 输出：serde IPC 契约及 ts-rs 前端类型。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AssetMoveReplay {
    pub asset_id: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FolderMutationResult {
    pub rel_path: String,
    pub warning: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrashMutationResult {
    pub affected: u32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TrashKind {
    Folder,
    Asset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrashEntry {
    pub root_id: String,
    pub trash_id: String,
    pub original_rel_path: String,
    pub original_name: String,
    pub kind: TrashKind,
    pub trashed_at: String,
    pub asset_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SubfolderCoverKind {
    Thumbnail,
    Waveform,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SubfolderCover {
    pub name: String,
    pub rel_dir: String,
    pub total_count: u32,
    pub cover_asset_id: Option<String>,
    pub cover_kind: Option<SubfolderCoverKind>,
    pub thumb_rel_path: Option<String>,
}
