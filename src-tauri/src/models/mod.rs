// 职责：集中声明共享模型子模块并保留原有 Rust 公开入口。
// 输入：各领域模型与 ts-rs 导出实现。
// 输出：crate::models 下稳定的共享数据契约及导出入口。
mod ai;
mod ai_search;
mod app_settings;
mod asset;
mod card_filters;
pub use card_filters::*;
mod copyright_status;
pub use copyright_status::{CopyrightStatus, SetAssetCopyrightStatusesRequest};
mod export;
mod export_headers;
mod edit_history;
pub use edit_history::{AssetEdit, AssetEditReceipt, AssetEditValue};
mod folders;
mod health;
mod ipc;
mod mcp;
mod media_specs;
mod media_engine;
pub use media_engine::*;
mod metadata;
mod network_proxy;
mod browser_tabs;
mod portal;
mod portal_export;
mod rights;
mod sniffer;
pub use browser_tabs::*;
pub use sniffer::{
    PortalDirectRequest, PortalJobState, PortalJobStatus, SnifferChange, SnifferDownloadRequest,
    SnifferItem, SnifferKind, SnifferPage,
};
mod sync;

pub use ai::*;
pub use ai_search::*;
pub use app_settings::{AppSettings, OnboardingPreferences};
pub use asset::{Asset, AssetCardView, ExtraJson, MediaType, MemoryTier, Note, ThumbStatus};
pub use export::export_bindings;
pub use folders::{FolderMutationResult, TrashEntry, TrashKind, TrashMutationResult};
pub use health::HealthStatus;
pub use ipc::{
    AssetCardPage, AssetCardQuery, AssetPathInfo, DragEffect, DragOutcome, FolderNode, GuardStatus,
    ImportDropResult, IpcError, RootInfo, RuntimePaths, ScanSummary,
};
pub use mcp::*;
pub use media_specs::{AssetMediaSpecs, AudioStreamSpecs};
pub use metadata::{AssetDetail, LabColor, NoteSaveResult, NoteWriteResult, TagSummary};
pub use network_proxy::NetworkProxyConfig;
pub use portal::*;
pub(crate) use rights::{
    validate_certificate, validate_source_key, validate_source_url, MAX_RIGHTS_MS,
};
pub use rights::{AssetRights, LicenseStatus, SaveAssetRightsRequest, CERTIFICATE_MAX_BYTES};
pub use sync::*;
pub use folders::{AssetMoveReplay, SubfolderCover, SubfolderCoverKind};
