// 职责：将手动、记忆及默认归档请求接入同一提交路径。
// 输入：暂存队列、显式或自动归档选项与窗口取消令牌。
// 输出：已提交素材 UUID、可选目录记忆告警。
use super::{index::file_media, FilingService};
use crate::{
    cancel::CancelToken,
    folders::inbox::UNCATEGORIZED_DIR,
    models::{IpcError, PortalArchiveRequest, PortalDestination},
    state::AppState,
};

#[derive(Clone, Copy)]
pub(crate) struct ArchiveOptions {
    pub remember: bool,
    pub include_certificate: bool,
    pub use_default: bool,
}

pub(in crate::portal) type FiledMedia = (String, Option<String>, std::path::PathBuf);

impl FilingService {
    pub fn archive(
        &mut self,
        s: &AppState,
        request: PortalArchiveRequest,
    ) -> Result<String, IpcError> {
        self.archive_with_cancel(s, request, &CancelToken::new())
    }

    pub fn archive_with_cancel(
        &mut self,
        s: &AppState,
        request: PortalArchiveRequest,
        portal_cancel: &CancelToken,
    ) -> Result<String, IpcError> {
        self.archive_options(
            s,
            request,
            ArchiveOptions {
                remember: false,
                include_certificate: true,
                use_default: false,
            },
            portal_cancel,
        )
        .map(|(asset, _, _)| asset)
    }

    pub fn archive_remembered(
        &mut self,
        s: &AppState,
        request: PortalArchiveRequest,
    ) -> Result<String, IpcError> {
        self.archive_options(
            s,
            request,
            ArchiveOptions {
                remember: true,
                include_certificate: true,
                use_default: false,
            },
            &CancelToken::new(),
        )
        .map(|(asset, _, _)| asset)
    }

    pub fn archive_default(
        &mut self,
        s: &AppState,
        id: &str,
        root_id: &str,
        cancel: &CancelToken,
    ) -> Result<String, IpcError> {
        self.archive_default_options(s, id, root_id, (true, true), true, cancel)
            .map(|(asset, _, _)| asset)
    }

    pub(crate) fn archive_default_options(
        &mut self,
        s: &AppState,
        id: &str,
        root_id: &str,
        fields: (bool, bool),
        silent: bool,
        cancel: &CancelToken,
    ) -> Result<FiledMedia, IpcError> {
        let item = self.queue[self.position(id)?].view.clone();
        let media = self.queue[self.position(id)?].pixabay_download.clone();
        let outcome = self.archive_options(
            s,
            PortalArchiveRequest {
                id: item.id,
                stem: item.stem,
                destination: PortalDestination {
                    root_id: root_id.into(),
                    rel_dir: UNCATEGORIZED_DIR.into(),
                },
                tags: if fields.0 { item.tags } else { Vec::new() },
                author_name: item.author_name,
                license_status: item.license_status,
                license_label: item.license_label,
            },
            ArchiveOptions {
                remember: false,
                include_certificate: fields.1,
                use_default: true,
            },
            cancel,
        )?;
        if let Some(media) = media {
            media.progress.lock().unwrap().tags.silent_tags = silent && fields.0;
        }
        Ok(outcome)
    }

    pub(crate) fn archive_options(
        &mut self,
        s: &AppState,
        request: PortalArchiveRequest,
        options: ArchiveOptions,
        cancel: &CancelToken,
    ) -> Result<FiledMedia, IpcError> {
        let pos = self.position(&request.id)?;
        let pending = &self.queue[pos];
        let root_id = request.destination.root_id.clone();
        let outcome = file_media(s, pending, request, options, cancel)?;
        if let Some(download) = &pending.pixabay_download {
            download.progress.lock().unwrap().filed = Some((root_id, outcome.0.clone()));
        }
        self.queue.remove(pos);
        Ok(outcome)
    }
}
