// 职责：集中导出前端使用的 ts-rs 类型和项目头部。
// 输入：共享模型、媒体与导入 IPC 契约，以及目标目录。
// 输出：与原导出顺序和格式一致的 TypeScript 绑定。
use ts_rs::TS;

use super::{
    ai, ai_search, export_headers, mcp, portal_export, AppSettings, Asset, AssetCardPage,
    AssetCardQuery, AssetCardView, AssetDetail, AssetMediaSpecs, AssetPathInfo, AssetRights,
    DragOutcome, FolderMutationResult, FolderNode, GuardStatus, HealthStatus, ImportDropResult,
    IpcError, LabColor, Note, NoteSaveResult, NoteWriteResult, RootInfo, RuntimePaths,
    SaveAssetRightsRequest, ScanSummary, SyncAction, SyncConfig, SyncConfigUpdate, SyncConfigView,
    SyncConflictInfo, SyncStatus, TagSummary, TrashEntry, TrashMutationResult,
};

/// 由 ts-rs 导出到前端的全部顶层类型（依赖类型会被递归导出）。
pub fn export_bindings(out_dir: &std::path::Path) -> Result<(), ts_rs::ExportError> {
    use crate::media::video_contract::{VideoPreviewRequest, VideoPreviewSession};
    mcp::export(out_dir)?;
    super::MediaEngineHealth::export_all_to(out_dir)?;
    super::MediaToolKind::export_all_to(out_dir)?;
    crate::media::still_contract::StillPreview::export_all_to(out_dir)?;
    VideoPreviewRequest::export_all_to(out_dir)?;
    VideoPreviewSession::export_all_to(out_dir)?;
    Asset::export_all_to(out_dir)?;
    Note::export_all_to(out_dir)?;
    AssetCardView::export_all_to(out_dir)?;
    super::SetAssetCopyrightStatusesRequest::export_all_to(out_dir)?;
    AppSettings::export_all_to(out_dir)?;
    super::OnboardingPreferences::export_all_to(out_dir)?;
    crate::commands::onboarding::OnboardingStatus::export_all_to(out_dir)?;
    crate::commands::onboarding::OnboardingEnvironment::export_all_to(out_dir)?;
    GuardStatus::export_all_to(out_dir)?;
    SyncConfig::export_all_to(out_dir)?;
    SyncConfigView::export_all_to(out_dir)?;
    SyncConfigUpdate::export_all_to(out_dir)?;
    SyncStatus::export_all_to(out_dir)?;
    SyncAction::export_all_to(out_dir)?;
    SyncConflictInfo::export_all_to(out_dir)?;
    super::BisyncHealth::export_all_to(out_dir)?;
    super::BisyncPreparation::export_all_to(out_dir)?;
    super::SyncMediaConflict::export_all_to(out_dir)?;
    super::SyncMediaConflictResolution::export_all_to(out_dir)?;
    HealthStatus::export_all_to(out_dir)?;
    IpcError::export_all_to(out_dir)?;
    RootInfo::export_all_to(out_dir)?;
    FolderNode::export_all_to(out_dir)?;
    super::AssetEditReceipt::export_all_to(out_dir)?;
    super::AssetEdit::export_all_to(out_dir)?;
    super::AssetMoveReplay::export_all_to(out_dir)?;
    super::SubfolderCover::export_all_to(out_dir)?;
    FolderMutationResult::export_all_to(out_dir)?;
    TrashMutationResult::export_all_to(out_dir)?;
    TrashEntry::export_all_to(out_dir)?;
    ScanSummary::export_all_to(out_dir)?;
    AssetCardQuery::export_all_to(out_dir)?;
    AssetCardPage::export_all_to(out_dir)?;
    AssetPathInfo::export_all_to(out_dir)?;
    RuntimePaths::export_all_to(out_dir)?;
    DragOutcome::export_all_to(out_dir)?;
    AssetDetail::export_all_to(out_dir)?;
    crate::rights_rules::AssetRightsView::export_all_to(out_dir)?;
    AssetRights::export_all_to(out_dir)?;
    SaveAssetRightsRequest::export_all_to(out_dir)?;
    AssetMediaSpecs::export_all_to(out_dir)?;
    LabColor::export_all_to(out_dir)?;
    NoteSaveResult::export_all_to(out_dir)?;
    NoteWriteResult::export_all_to(out_dir)?;
    TagSummary::export_all_to(out_dir)?;
    ImportDropResult::export_all_to(out_dir)?;
    ai::export(out_dir)?;
    ai_search::export(out_dir)?;
    portal_export::export(out_dir)?;
    crate::update::UpdateCheckResult::export_all_to(out_dir)?;
    crate::media::live_events::MediaMetadataUpdate::export_all_to(out_dir)?;
    crate::commands::media::MediaEnrichmentStatus::export_all_to(out_dir)?;
    export_headers::prepend(out_dir)?;
    Ok(())
}
