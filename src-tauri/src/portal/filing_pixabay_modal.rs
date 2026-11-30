// 职责：将弹窗字段补到本次下载的归档卡或已归档素材。
// 输入：受信的下载句柄、原生源页及只读弹窗结果。
// 输出：有实际变化时返回既有主窗刷新事件的数据。
use std::sync::Arc;

use url::Url;

use super::{cert_key, FilingService, PixabayDownload};
use crate::{
    models::{IpcError, PortalChange, PortalDownloadView},
    state::AppState,
};

impl FilingService {
    pub fn apply_pixabay_modal(
        &mut self,
        state: &AppState,
        download: &Arc<PixabayDownload>,
        page: &Url,
        json: &str,
    ) -> Result<Option<PortalChange>, IpcError> {
        let (author, source_url) = download.details(page, json);
        let mut progress = download.progress.lock().unwrap();
        if progress.author.is_empty() && !author.is_empty() {
            progress.author = author;
        }
        if progress.source_url.is_empty() && !source_url.is_empty() {
            progress.source_url = source_url;
        }
        if let Some((root_id, asset_id)) = &progress.filed {
            let changed = state.db.fill_pixabay_rights(
                asset_id.clone(),
                download.source_id().to_owned(),
                progress.author.clone(),
                progress.source_url.clone(),
                state.device_id.clone(),
            )?;
            return Ok(changed.then(|| PortalChange {
                root_id: Some(root_id.clone()),
                asset_id: Some(asset_id.clone()),
                notice: None,
            }));
        }
        let changed = self.queue.iter_mut().any(|pending| {
            cert_key(&pending.view, download.source_id())
                && pending
                    .pixabay_download
                    .as_ref()
                    .is_some_and(|item| Arc::ptr_eq(item, download))
                && fill_missing(&mut pending.view, &progress.author, &progress.source_url)
        });
        Ok(changed.then(PortalChange::default))
    }
}

pub(super) fn fill_missing(view: &mut PortalDownloadView, author: &str, source_url: &str) -> bool {
    let author_changed = view.author_name.is_empty() && !author.is_empty();
    let url_changed = view.source_url.is_empty() && !source_url.is_empty();
    if author_changed {
        view.author_name = author.to_owned();
    }
    if url_changed {
        view.source_url = source_url.to_owned();
    }
    author_changed || url_changed
}
