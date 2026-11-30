// 职责：在待归档卡上结合页面与已验证的 Pixabay 证书信息。
// 输入：证书原文、已识别的来源资产及私有暂存路径。
// 输出：带证书的归档卡，或受限读取的字节。
use std::{io::Read, path::Path};

use super::{certificate::PixabayCertificate, disk, PIXABAY};
use crate::models::{IpcError, PortalDownloadView, CERTIFICATE_MAX_BYTES};

pub(super) fn cert_key(view: &PortalDownloadView, id: &str) -> bool {
    !id.is_empty() && view.source_platform == PIXABAY && view.source_asset_id == id
}

pub(super) fn apply_certificate(view: &mut PortalDownloadView, cert: &PixabayCertificate) {
    view.has_certificate = true;
    if view.author_name.is_empty() {
        view.author_name = cert.author.clone();
    }
    if view.source_url.is_empty() {
        view.source_url = cert.source_url.clone();
    }
}

pub(super) fn certificate_bytes(path: &Path) -> Result<Vec<u8>, IpcError> {
    let mut bytes = Vec::new();
    disk::open_staged(path)?
        .take(CERTIFICATE_MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(disk::io_error)?;
    Ok(bytes)
}
