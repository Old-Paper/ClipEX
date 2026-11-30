// 职责：管理媒体下载队列与短期缓存的授权证书。
// 输入：原生下载回调及主窗归档请求。
// 输出：无私有路径的队列和已提交的素材标识。
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use rusqlite::OptionalExtension;

use super::{
    certificate::{self, PixabayCertificate},
    metadata,
    transfer::FinishedDownload,
};
use crate::{
    db::notes::unix_ms,
    models::{IpcError, PortalDownloadView},
    state::AppState,
};

#[path = "filing_certificate.rs"]
mod filing_certificate;
#[path = "filing_pixabay_modal.rs"]
mod filing_pixabay_modal;
#[path = "filing_pixabay_tags.rs"]
mod filing_pixabay_tags;
use super::pixabay_modal::PixabayDownload;
use filing_certificate::{apply_certificate, cert_key, certificate_bytes};

#[path = "filing_disk.rs"]
mod disk;
#[path = "filing_index.rs"]
mod index;
#[path = "filing_memory.rs"]
mod memory;

pub use memory::{clear_directory_memory, directory_memory, set_default_directory};

#[cfg(windows)]
pub(super) fn open_published_for_probe(path: &std::path::Path) -> Result<fs::File, IpcError> {
    disk::open_staged(path)
}

#[path = "filing_routes.rs"]
mod routes;
pub(super) use routes::ArchiveOptions;

const CERT_TTL: Duration = Duration::from_secs(10 * 60);
const CERT_CAPACITY: usize = 32;
const QUEUE_CAPACITY: usize = 32;
const PIXABAY: &str = "pixabay";
pub(super) const AUTO_CERTIFICATE_BOUND: &str = "已自动下载并绑定 Pixabay 授权证书";

#[derive(Debug, PartialEq, Eq)]
pub enum Ingest {
    Queued(String),
    CertificateBound {
        root_id: Option<String>,
        asset_id: String,
    },
    CertificateStored,
}

struct Staged(PathBuf);

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct Pending {
    staged: Staged,
    view: PortalDownloadView,
    certificate: Option<ReceivedCertificate>,
    downloaded_at: i64,
    pixabay_download: Option<std::sync::Arc<PixabayDownload>>,
}

struct ReceivedCertificate {
    data: PixabayCertificate,
    automatic: bool,
}

struct CachedCertificate {
    certificate: ReceivedCertificate,
    expires: Instant,
}

#[derive(Default)]
pub struct FilingService {
    queue: VecDeque<Pending>,
    certificates: VecDeque<CachedCertificate>,
    #[cfg(windows)]
    pub(super) tag_certificate: Option<(String, String, String)>,
}

impl FilingService {
    pub fn views(&self) -> Vec<PortalDownloadView> {
        self.queue.iter().map(|p| p.view.clone()).collect()
    }

    pub fn ingest(&mut self, s: &AppState, download: FinishedDownload) -> Result<Ingest, IpcError> {
        let staged = Staged(download.path);
        let now = Instant::now();
        self.certificates.retain(|entry| entry.expires > now);
        let expected = download.metadata.automatic_certificate_asset_id.as_deref();
        if expected.is_some() || certificate::candidate(&download.suggested_name) {
            if !metadata::is_pixabay(&download.site, &download.page_url, download.mock) {
                return Err(IpcError::new(
                    "portal_unsupported",
                    "仅支持受认可的媒体或 Pixabay 授权证书。",
                ));
            }
            let mut candidates = self
                .queue
                .iter()
                .filter(|item| cert_key(&item.view, &item.view.source_asset_id));
            let queued_id = candidates
                .next()
                .filter(|_| candidates.next().is_none())
                .map(|item| item.view.source_asset_id.as_str());
            let parsed = certificate::parse(
                &certificate_bytes(&staged.0)?,
                &download.suggested_name,
                &download.page_url,
                if expected.is_some() { None } else { queued_id },
            )
            .map_err(certificate::CertificateError::ipc)?;
            if expected.is_some_and(|id| parsed.asset_id != id) {
                return Err(certificate::CertificateError::Format.ipc());
            }
            #[cfg(windows)]
            let hint = (
                download.page_url,
                parsed.asset_id.clone(),
                parsed.source_url.clone(),
            );
            let result = self.bind_certificate(
                s,
                ReceivedCertificate {
                    data: parsed,
                    automatic: expected.is_some(),
                },
                now,
            );
            #[cfg(windows)]
            if result.is_ok() && !hint.2.is_empty() {
                self.tag_certificate = Some(hint);
            }
            return result;
        }
        let mut view = metadata::derive(
            &download.site,
            &download.page_url,
            &download.suggested_name,
            &download.metadata,
            download.mock,
        )?;
        if self.queue.len() == QUEUE_CAPACITY {
            return Err(IpcError::new("portal_queue_full", "待归档队列已满。"));
        }
        let source = disk::open_staged(&staged.0)?;
        if source.metadata().map_err(disk::io_error)?.len() == 0 {
            return Err(IpcError::new("portal_empty_download", "下载文件为空。"));
        }
        let pixabay_download = download
            .metadata
            .pixabay_download
            .filter(|download| cert_key(&view, download.source_id()));
        if let Some(download) = &pixabay_download {
            let progress = download.progress.lock().unwrap();
            filing_pixabay_modal::fill_missing(&mut view, &progress.author, &progress.source_url);
            filing_pixabay_tags::apply(&mut view, "", &progress.tags.native);
        }
        let certificate = if cert_key(&view, &view.source_asset_id) {
            let position = self
                .certificates
                .iter()
                .position(|entry| entry.certificate.data.asset_id == view.source_asset_id);
            position
                .and_then(|i| self.certificates.remove(i))
                .map(|entry| entry.certificate)
        } else {
            None
        };
        if let Some(cert) = &certificate {
            apply_certificate(&mut view, &cert.data);
        }
        view.id = uuid::Uuid::new_v4().to_string();
        let id = view.id.clone();
        self.queue.push_back(Pending {
            staged,
            view,
            certificate,
            downloaded_at: unix_ms(),
            pixabay_download,
        });
        Ok(Ingest::Queued(id))
    }

    fn bind_certificate(
        &mut self,
        s: &AppState,
        parsed: ReceivedCertificate,
        now: Instant,
    ) -> Result<Ingest, IpcError> {
        let id = &parsed.data.asset_id;
        let mut matches = self
            .queue
            .iter_mut()
            .filter(|item| cert_key(&item.view, id));
        if let Some(only) = matches.next() {
            if matches.next().is_some() {
                return Err(IpcError::new(
                    "rights_source_ambiguous",
                    "多个素材使用同一 Pixabay 编号，未绑定证书。",
                ));
            }
            apply_certificate(&mut only.view, &parsed.data);
            only.certificate = Some(parsed);
            return Ok(Ingest::CertificateStored);
        }
        match s.db.bind_asset_rights_certificate_details(
            PIXABAY,
            id,
            parsed.data.text.clone(),
            parsed.data.author.clone(),
            parsed.data.source_url.clone(),
            &s.device_id,
        ) {
            Ok(rights) => {
                let root_id = s.db.read(|conn| {
                    Ok(conn
                        .query_row(
                            "SELECT root_id FROM locations WHERE asset_id=?1 AND missing=0",
                            [&rights.asset_id],
                            |row| row.get(0),
                        )
                        .optional()?)
                })?;
                Ok(Ingest::CertificateBound {
                    root_id,
                    asset_id: rights.asset_id,
                })
            }
            Err(err) if err.code == "rights_source_not_found" => {
                self.certificates
                    .retain(|entry| entry.certificate.data.asset_id != *id);
                if self.certificates.len() == CERT_CAPACITY {
                    self.certificates.pop_front();
                }
                self.certificates.push_back(CachedCertificate {
                    certificate: parsed,
                    expires: now + CERT_TTL,
                });
                Ok(Ingest::CertificateStored)
            }
            Err(err) if err.code == "rights_source_ambiguous" => Err(IpcError::new(
                "rights_source_ambiguous",
                "多个素材使用同一 Pixabay 编号，未绑定证书。",
            )),
            Err(err) => Err(err),
        }
    }

    pub fn discard(&mut self, id: &str) -> Result<(), IpcError> {
        let pos = self.position(id)?;
        self.queue.remove(pos);
        Ok(())
    }

    pub fn clear(&mut self) {
        self.queue.clear();
        self.certificates.clear();
    }

    fn position(&self, id: &str) -> Result<usize, IpcError> {
        self.queue
            .iter()
            .position(|p| p.view.id == id)
            .ok_or_else(|| IpcError::new("portal_download_missing", "该下载已归档、移除或过期。"))
    }
}
