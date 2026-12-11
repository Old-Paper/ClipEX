// 职责：区分真实导航失败与转为下载时 WebView2 报告的导航中断。
// 输入：同一 STA 上的导航 ID、最终 URI、已接管下载与完成状态。
// 输出：只在已接管的精确匹配下载上保留当前文档，其余照常报错。
use std::{cell::RefCell, rc::Rc, time::Duration};

use webview2_com::Microsoft::Web::WebView2::Win32::*;

use super::Context;
use crate::portal::{
    diagnostics::{issue, navigation, warning},
    lifecycle,
};

// NavigationCompleted can arrive before DownloadStarting for an attachment response.
const DOWNLOAD_HANDOFF: Duration = Duration::from_secs(2);
const MAX_REDIRECT_HOPS: usize = 16;

#[derive(Clone, Default)]
pub(super) struct DownloadNavigation(Rc<RefCell<Option<PendingNavigation>>>);

struct PendingNavigation {
    id: u64,
    urls: Vec<url::Url>,
    accepted: bool,
}

#[derive(PartialEq, Eq, Debug)]
enum Handoff {
    Download,
    Wait,
    Unrelated,
}

fn pixabay_cdn_redirect(urls: &[url::Url], target: &url::Url) -> bool {
    let Some(first) = urls.first() else {
        return false;
    };
    let from_pixabay_download = matches!(first.host_str(), Some("pixabay.com" | "www.pixabay.com"))
        && (first.path().to_ascii_lowercase().contains("download")
            || first
                .query_pairs()
                .any(|(k, _)| k.eq_ignore_ascii_case("attachment")));
    let to_pixabay_host = target.scheme() == "https"
        && target.host_str().is_some_and(|host| {
            host == "pixabay.com"
                || host
                    .strip_suffix(".pixabay.com")
                    .is_some_and(|sub| !sub.is_empty())
        });
    from_pixabay_download && to_pixabay_host
}

impl DownloadNavigation {
    pub(super) fn started(&self, id: u64, mut url: url::Url) {
        url.set_fragment(None);
        let mut state = self.0.borrow_mut();
        if let Some(current) = state.as_mut().filter(|p| p.id == id) {
            if !current.urls.contains(&url) && current.urls.len() < MAX_REDIRECT_HOPS {
                current.urls.push(url);
            }
            return;
        }
        *state = Some(PendingNavigation {
            id,
            urls: vec![url],
            accepted: false,
        });
    }

    pub(super) fn is_handoff(&self, source: &url::Url, uri: &str) -> bool {
        let Ok(mut target) = url::Url::parse(uri) else {
            return false;
        };
        let mut source = source.clone();
        target.set_fragment(None);
        source.set_fragment(None);
        self.0.borrow().as_ref().is_some_and(|p| {
            p.urls.contains(&source)
                && (p.urls.contains(&target) || pixabay_cdn_redirect(&p.urls, &target))
        })
    }

    pub(super) fn accepted(&self, uri: &str) {
        let Ok(mut url) = url::Url::parse(uri) else {
            return;
        };
        url.set_fragment(None);
        if let Some(current) = self.0.borrow_mut().as_mut().filter(|p| {
            p.urls.contains(&url) || pixabay_cdn_redirect(&p.urls, &url)
        }) {
            current.accepted = true;
        }
    }

    pub(super) fn finish(&self, id: u64) -> bool {
        let mut state = self.0.borrow_mut();
        state.as_ref().is_some_and(|current| current.id == id)
            && state.take().is_some_and(|current| current.accepted)
    }

    fn on_interrupt(&self, id: u64) -> Handoff {
        let mut state = self.0.borrow_mut();
        match state.as_ref().filter(|current| current.id == id) {
            Some(current) if current.accepted => {
                state.take();
                Handoff::Download
            }
            Some(_) => Handoff::Wait,
            None => Handoff::Unrelated,
        }
    }

    pub(super) fn resolve_interrupt(
        &self,
        ctx: &Context,
        id: u64,
        status: COREWEBVIEW2_WEB_ERROR_STATUS,
    ) -> bool {
        let already_accepted = self
            .0
            .borrow()
            .as_ref()
            .is_some_and(|current| current.id == id && current.accepted);
        if !already_accepted
            && !matches!(
                status,
                COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED
                    | COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED
                    | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED
            )
        {
            return false;
        }
        match self.on_interrupt(id) {
            Handoff::Download => lifecycle::navigation_completed(ctx, id),
            Handoff::Unrelated => return false,
            Handoff::Wait => {
                let ctx = ctx.clone();
                // The tracker is STA-only. Fetch it from the active Native after the callback
                // window; never keep the controller (or pass its COM handles) on a worker.
                let code = status.0;
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(DOWNLOAD_HANDOFF).await;
                    let app = ctx.app.clone();
                    if app
                        .run_on_main_thread(move || {
                            if lifecycle::consume_download(&ctx, id) {
                                lifecycle::navigation_completed(&ctx, id);
                            } else {
                                lifecycle::navigation_failed(&ctx, id, navigation(code));
                            }
                        })
                        .is_err()
                    {
                        warning(&issue(
                            "main_thread",
                            "dispatch_failed",
                            "无法在主线程确认下载接管。",
                        ));
                    }
                });
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_can_be_admitted_before_or_after_navigation_completes() {
        let tracker = DownloadNavigation::default();
        let uri = "https://cdn.example.com/clip%20one.mp3?signature=123";
        tracker.started(1, url::Url::parse(uri).unwrap());
        assert!(tracker.is_handoff(&url::Url::parse(uri).unwrap(), uri));
        assert!(!tracker.is_handoff(
            &url::Url::parse("https://cdn.example.com/unrelated").unwrap(),
            uri
        ));
        assert_eq!(tracker.on_interrupt(1), Handoff::Wait);
        tracker.accepted(uri);
        assert!(tracker.finish(1));
        tracker.started(2, url::Url::parse(uri).unwrap());
        tracker.accepted(uri);
        assert_eq!(tracker.on_interrupt(2), Handoff::Download);
        assert_eq!(tracker.on_interrupt(2), Handoff::Unrelated);
    }

    #[test]
    fn genuine_failure_and_superseded_navigation_cannot_claim_download() {
        let tracker = DownloadNavigation::default();
        let uri = "https://cdn.example.com/clip.mp3?signature=123";
        tracker.started(3, url::Url::parse(uri).unwrap());
        tracker.accepted("https://cdn.example.com/clip.mp3?signature=456");
        assert_eq!(tracker.on_interrupt(3), Handoff::Wait);
        assert!(!tracker.finish(3));
        tracker.started(4, url::Url::parse(uri).unwrap());
        tracker.started(5, url::Url::parse(uri).unwrap());
        tracker.accepted(uri);
        assert!(!tracker.finish(4));
        assert!(tracker.finish(5));
    }

    #[test]
    fn multi_hop_redirected_download_preserves_intermediate_handoff_urls() {
        let tracker = DownloadNavigation::default();
        let hop1 = "https://pixabay.com/videos/download/video-12345_large.mp4?attachment";
        let hop2 = "https://cdn.pixabay.com/download/video/2025/01/clip-12345.mp4?filename=clip.mp4";
        tracker.started(7, url::Url::parse(hop1).unwrap());
        tracker.started(7, url::Url::parse(hop2).unwrap());
        assert!(tracker.is_handoff(&url::Url::parse(hop1).unwrap(), hop2));
        assert!(tracker.is_handoff(&url::Url::parse(hop2).unwrap(), hop2));
        tracker.accepted(hop2);
        assert_eq!(tracker.on_interrupt(7), Handoff::Download);

        // Even if an internal Pixabay download redirect did not emit a second started() hop:
        tracker.started(8, url::Url::parse(hop1).unwrap());
        assert!(tracker.is_handoff(&url::Url::parse(hop1).unwrap(), hop2));
        tracker.accepted(hop2);
        assert!(tracker.finish(8));
    }
}
