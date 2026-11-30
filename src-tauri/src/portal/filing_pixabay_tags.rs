// 职责：把已验证的 Pixabay 标签增量写入本次归档卡或静默归档素材。
// 输入：受信的下载句柄、详情候选、清洗前标签与应用状态。
// 输出：只在确有变化时返回既有主窗刷新数据。
use std::sync::Arc;

use url::Url;

use super::{cert_key, FilingService, PixabayDownload};
use crate::{
    models::{IpcError, PortalChange, PortalDownloadView},
    portal::pixabay_tags::{clean, detail, merge},
    state::AppState,
};

impl FilingService {
    pub fn apply_pixabay_tags(
        &mut self,
        state: &AppState,
        download: &Arc<PixabayDownload>,
        page: &Url,
        source: &str,
        tags: &[String],
        mock: bool,
    ) -> Result<Option<PortalChange>, IpcError> {
        let url = detail(page, source, download.source_id(), mock)
            .and_then(|url| crate::portal::metadata::rights_url(&url))
            .unwrap_or_default();
        let mut progress = download.progress.lock().unwrap();
        if progress.source_url.is_empty() && !url.is_empty() {
            progress.source_url = url;
        }
        let previous = progress.tags.native.len();
        merge(&mut progress.tags.native, &clean(tags), 8);
        if let Some((root_id, asset_id)) = &progress.filed {
            let tags = &progress.tags.native[previous..];
            let changed = progress.tags.silent_tags
                && !tags.is_empty()
                && state.db.batch_update_tags(
                    vec![asset_id.clone()],
                    tags.to_vec(),
                    Vec::new(),
                    &state.device_id,
                )? > 0;
            let source_changed = !progress.source_url.is_empty()
                && state.db.fill_pixabay_rights(
                    asset_id.clone(),
                    download.source_id().to_owned(),
                    String::new(),
                    progress.source_url.clone(),
                    state.device_id.clone(),
                )?;
            return Ok((changed || source_changed).then(|| PortalChange {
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
                && apply(
                    &mut pending.view,
                    &progress.source_url,
                    &progress.tags.native,
                )
        });
        Ok(changed.then(PortalChange::default))
    }
}

pub(super) fn apply(view: &mut PortalDownloadView, source_url: &str, tags: &[String]) -> bool {
    let url_changed = view.source_url.is_empty() && !source_url.is_empty();
    if url_changed {
        view.source_url = source_url.to_owned();
    }
    merge(&mut view.tags, tags, 9) || url_changed
}
