// 职责：把嗅探下载交给原有的原子归档和索引事务。
// 输入：已下载的暂存文件、验证后的内容类型和显式保存目标。
// 输出：新素材与探测路径或既有素材 ID，不附加任何认证或标签。
use std::path::PathBuf;

pub(in crate::portal) use super::index::FileOutcome;
use super::{index, ArchiveOptions, Pending, Staged};
use crate::{
    cancel::CancelToken,
    db::notes::unix_ms,
    models::{
        IpcError, LicenseStatus, MediaType, PortalArchiveRequest, PortalContentKind,
        PortalDestination, PortalDownloadView,
    },
    state::AppState,
};

pub(in crate::portal) struct SniffedFile {
    pub path: PathBuf,
    pub stem: String,
    pub extension: &'static str,
    pub media_type: MediaType,
    pub source_url: String,
}

pub(in crate::portal) fn file(
    state: &AppState,
    download: SniffedFile,
    destination: PortalDestination,
    deduplicate: bool,
    cancel: &CancelToken,
) -> Result<FileOutcome, IpcError> {
    let id = uuid::Uuid::new_v4().to_string();
    let pending = Pending {
        staged: Staged(download.path),
        view: PortalDownloadView {
            id: id.clone(),
            stem: download.stem.clone(),
            extension: download.extension.into(),
            media_type: download.media_type,
            content_kind: PortalContentKind::Other,
            source_platform: String::new(),
            source_asset_id: String::new(),
            source_url: download.source_url,
            author_name: String::new(),
            license_status: LicenseStatus::Unverified,
            license_label: String::new(),
            tags: Vec::new(),
            has_certificate: false,
        },
        certificate: None,
        downloaded_at: unix_ms(),
        pixabay_download: None,
    };
    let outcome = index::file_or_duplicate(
        state,
        &pending,
        PortalArchiveRequest {
            id,
            stem: download.stem,
            destination,
            tags: Vec::new(),
            author_name: String::new(),
            license_status: LicenseStatus::Unverified,
            license_label: String::new(),
        },
        ArchiveOptions {
            remember: false,
            include_certificate: false,
            use_default: false,
        },
        deduplicate,
        cancel,
    )?;
    if let FileOutcome::Saved((id, _, _)) = &outcome {
        // The pending row is committed and the publication handle is closed. Enqueue it by
        // identity now; filesystem notices remain useful for reconciliation, not admission.
        state.enrichment.enqueue(id.clone());
    }
    Ok(outcome)
}
