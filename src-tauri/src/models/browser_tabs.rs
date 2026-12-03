// 职责：定义浏览器标签、工作区快照和主窗布局及授权确认。
// 输入：Rust 标签状态机、原生视图生命周期和已验证的目标修订。
// 输出：不含控制器引用或下载凭据的类型化快照与 ACK。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{PortalDownloadView, PortalMode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PortalTabKind {
    #[default]
    Start,
    Web,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PortalViewportStatus {
    #[default]
    Sleeping,
    Booting,
    Ready,
    Error,
    GuardPaused,
}

#[derive(Clone, Debug, Serialize, TS)]
pub struct PortalDiagnostic {
    pub stage: String,
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize, TS)]
pub struct PortalTabView {
    pub tab_id: String,
    pub kind: PortalTabKind,
    pub site_id: Option<String>,
    pub url: Option<String>,
    pub title: String,
    pub suspended: bool,
    pub status: PortalViewportStatus,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub last_active_seq: u32,
}

#[derive(Clone, Debug, Default, Serialize, TS)]
pub struct PortalWorkspaceView {
    pub active_tab_id: Option<String>,
    pub workspace_epoch: String,
    pub revision: u32,
    pub tabs: Vec<PortalTabView>,
    pub queue: Vec<PortalDownloadView>,
    pub sleeping: bool,
    pub status: PortalViewportStatus,
    pub diagnostic: Option<PortalDiagnostic>,
    pub guard_process: Option<String>,
    pub mode: PortalMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
pub struct PortalLayoutAck {
    pub tab_id: String,
    pub layout_seq: u32,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
pub struct PortalTargetAck {
    pub tab_id: String,
    pub target_rev: u32,
    pub selection_seq: u32,
}
