// 职责：定义原生下载回调到归档工作线程的单向交接。
// 输入：受控站点、浏览器建议文件名、只读 DOM 快照与私有文件。
// 输出：Rust 内部交接结构；不跨 IPC 向网页暴露。
use std::path::PathBuf;

use serde::Deserialize;

use crate::models::PortalSite;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct PageMetadata {
    pub title: String,
    pub og_title: String,
    pub author: String,
    pub license_url: String,
    pub tags: Vec<String>,
    pub content_hint: String,
    #[serde(skip)]
    pub automatic_certificate_asset_id: Option<String>,
    #[serde(skip)]
    pub pixabay_download: Option<std::sync::Arc<super::pixabay_modal::PixabayDownload>>,
}

pub struct FinishedDownload {
    pub site: PortalSite,
    pub page_url: String,
    pub suggested_name: String,
    pub path: PathBuf,
    pub metadata: PageMetadata,
    pub mock: bool,
}
