// 职责：定义素材网嗅探的主视图 IPC 契约。
// 输入：原生探针整理后的媒体摘要及用户选中的保存目标。
// 输出：不含远端候选地址的页面快照及其 TS 类型。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{MediaType, PortalDestination};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, TS)]
#[serde(rename_all = "snake_case")]
pub enum SnifferKind {
    Image,
    Video,
    Audio,
}

impl SnifferKind {
    pub(crate) fn media_type(self) -> MediaType {
        match self {
            Self::Image => MediaType::Image,
            Self::Video => MediaType::Video,
            Self::Audio => MediaType::Audio,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
pub struct SnifferItem {
    pub key: String,
    pub name: String,
    pub kind: SnifferKind,
    pub label: String,
    pub preview: bool,
}

#[derive(Clone, Debug, Serialize, TS)]
pub struct SnifferPage {
    pub tab_id: String,
    pub epoch: String,
    pub page: String,
    pub items: Vec<SnifferItem>,
    pub primary_key: Option<String>,
    pub revision: u32,
}

#[derive(Clone, Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SnifferDownloadRequest {
    pub tab_id: String,
    pub epoch: String,
    pub key: String,
    pub destination: PortalDestination,
    pub target_rev: u32,
    pub request_id: String,
}

#[derive(Clone, Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PortalDirectRequest {
    pub tab_id: String,
    pub epoch: String,
    pub key: String,
    pub target_rev: u32,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, TS)]
pub struct SnifferChange {
    pub tab_id: String,
    pub epoch: String,
    pub revision: u32,
    pub page: Option<SnifferPage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PortalJobState {
    Accepted,
    Downloading,
    Saved,
    Duplicate,
    Failed,
}

#[derive(Clone, Debug, Serialize, TS)]
pub struct PortalJobStatus {
    pub tab_id: String,
    pub epoch: String,
    pub request_id: String,
    pub state: PortalJobState,
    pub asset_id: Option<String>,
    pub code: Option<String>,
    pub message: Option<String>,
}
