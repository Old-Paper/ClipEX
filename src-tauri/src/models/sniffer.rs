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
    pub epoch: String,
    pub page: String,
    pub items: Vec<SnifferItem>,
    pub revision: u32,
}

#[derive(Debug, Deserialize, TS)]
pub struct SnifferDownloadRequest {
    pub epoch: String,
    pub key: String,
    pub destination: PortalDestination,
}

pub(super) fn export(out: &std::path::Path) -> Result<(), ts_rs::ExportError> {
    // The portal exporter adds the PortalDestination header after this call.
    SnifferPage::export_all_to(out)?;
    SnifferDownloadRequest::export_all_to(out)?;
    for name in [
        "SnifferKind",
        "SnifferItem",
        "SnifferPage",
        "SnifferDownloadRequest",
    ] {
        let path = out.join(format!("{name}.ts"));
        let generated = std::fs::read_to_string(&path)?;
        std::fs::write(path, format!("// 职责：展示嗅探资源或提交下载。\n// 输入：Rust 素材网嗅探 IPC 契约。\n// 输出：ts-rs 生成的 TypeScript 类型。\n{generated}"))?;
    }
    Ok(())
}
