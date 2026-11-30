// 职责：在原下载文档内运行单次、有界的详情标签读取和回填。
// 输入：原生下载句柄、实时快照、或已成功匹配的证书详情 URL。
// 输出：既有归档状态更新；文档变更、取消或超时均静默放弃。
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use tauri::{AppHandle, Manager};
use url::Url;
use uuid::Uuid;
use webview2_com::{ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2};

use super::{read_text, script, Attempt, Context};
use crate::{
    portal::{
        self, lifecycle,
        pixabay_modal::PixabayDownload,
        pixabay_tags::{self, TagSnapshot},
        Portal,
    },
    state::AppState,
};

struct Document {
    ctx: Context,
    source: Url,
    view: ICoreWebView2,
    downloads: VecDeque<Arc<PixabayDownload>>,
    requested: std::collections::HashSet<String>,
}

thread_local! {
    static DOCUMENT: RefCell<Option<Document>> = const { RefCell::new(None) };
}

pub(super) fn remember(ctx: &Context, view: &ICoreWebView2, attempt: &Attempt) {
    DOCUMENT.with_borrow_mut(|slot| {
        if !slot
            .as_ref()
            .is_some_and(|doc| doc.ctx.generation == ctx.generation && doc.source == attempt.source)
        {
            *slot = Some(Document {
                ctx: ctx.clone(),
                source: attempt.source.clone(),
                view: view.clone(),
                downloads: VecDeque::new(),
                requested: Default::default(),
            });
        }
        let doc = slot.as_mut().unwrap();
        if doc.downloads.len() == 32 {
            doc.downloads.pop_front();
        }
        doc.downloads.push_back(attempt.media.clone());
    });
}

pub(super) fn reset(generation: u64) {
    DOCUMENT.with_borrow_mut(|slot| {
        if slot
            .as_ref()
            .is_some_and(|doc| doc.ctx.generation == generation)
        {
            *slot = None;
        }
    });
}

fn live(doc: &Document) -> bool {
    let source = lifecycle::download_source(doc.ctx.generation).map(|(_, url)| url);
    source.as_deref() == Some(doc.source.as_str())
        && read_text(|raw| unsafe { doc.view.Source(raw) })
            .is_ok_and(|url| url == doc.source.as_str())
}

pub(super) fn snapshot(ctx: &Context, attempt: &Attempt, json: &str, modal_url: &str) {
    let Ok(snapshot) = serde_json::from_str::<TagSnapshot>(json) else {
        return;
    };
    let mock = ctx.config.mock.is_some();
    let source = [&snapshot.tag_source_url[..], modal_url]
        .into_iter()
        .find_map(|raw| {
            pixabay_tags::detail(&attempt.source, raw, attempt.media.source_id(), mock)
        });
    if snapshot.tags.is_empty() && source.is_none() {
        return;
    }
    submit(
        ctx,
        attempt.source.clone(),
        attempt.media.clone(),
        source,
        snapshot.tags,
        true,
    );
}

pub(in crate::portal) fn certificate(
    app: &AppHandle,
    (page, id, detail): (String, String, String),
) {
    let _ = app.run_on_main_thread(move || {
        let current = DOCUMENT.with_borrow(|slot| {
            let doc = slot
                .as_ref()
                .filter(|doc| doc.source.as_str() == page && live(doc))?;
            let mut matches = doc.downloads.iter().filter(|media| media.source_id() == id);
            let media = matches.next().filter(|_| matches.next().is_none())?.clone();
            Some((doc.ctx.clone(), doc.source.clone(), media))
        });
        if let Some((ctx, page, media)) = current {
            if let Some(url) =
                pixabay_tags::detail(&page, &detail, media.source_id(), ctx.config.mock.is_some())
            {
                submit(&ctx, page, media, Some(url), Vec::new(), true);
            }
        }
    });
}

fn submit(
    ctx: &Context,
    page: Url,
    media: Arc<PixabayDownload>,
    detail: Option<Url>,
    tags: Vec<String>,
    fallback: bool,
) {
    let ctx = ctx.clone();
    let cancel = ctx.app.state::<Portal>().window_cancel();
    tauri::async_runtime::spawn_blocking(move || {
        if cancel.is_cancelled() {
            return;
        }
        let portal = ctx.app.state::<Portal>();
        let mock = ctx.config.mock.is_some();
        let result = portal.filing.lock().unwrap().apply_pixabay_tags(
            &ctx.app.state::<AppState>(),
            &media,
            &page,
            detail.as_ref().map_or("", Url::as_str),
            &tags,
            mock,
        );
        if let Ok(Some(change)) = result {
            portal::notify(&ctx.app, change);
        }
        if fallback {
            if let Some(url) =
                detail.and_then(|url| media.claim_tag_detail(&page, url.as_str(), mock))
            {
                let app = ctx.app.clone();
                let _ = app.run_on_main_thread(move || start(ctx, page, media, url));
            }
        }
    });
}

fn start(ctx: Context, page: Url, media: Arc<PixabayDownload>, url: Url) {
    let view = DOCUMENT.with_borrow_mut(|slot| {
        let doc = slot.as_mut().filter(|doc| {
            doc.ctx.generation == ctx.generation && doc.source == page && live(doc)
        })?;
        // Also deduplicate repeated downloads of the same asset in this document.
        if doc.requested.len() >= 256 || !doc.requested.insert(media.source_id().to_owned()) {
            return None;
        }
        Some(doc.view.clone())
    });
    let Some(view) = view else {
        return;
    };
    let key = format!("__clipex_tags_{}", Uuid::new_v4().simple());
    let callback = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
    if script(
        &view,
        serde_json::json!({
            "page": page, "mode": "detail_tags", "id": media.source_id(), "href": url, "key": key,
        }),
        &callback,
    ) {
        poll(
            ctx,
            page,
            media,
            key,
            Instant::now() + Duration::from_secs(5),
        );
    }
}

fn active_view(ctx: &Context, page: &Url, media: &Arc<PixabayDownload>) -> Option<ICoreWebView2> {
    DOCUMENT.with_borrow(|slot| {
        let doc = slot.as_ref().filter(|doc| {
            doc.ctx.generation == ctx.generation
                && doc.source == *page
                && doc.downloads.iter().any(|item| Arc::ptr_eq(item, media))
                && live(doc)
        })?;
        Some(doc.view.clone())
    })
}

fn poll(ctx: Context, page: Url, media: Arc<PixabayDownload>, key: String, deadline: Instant) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let app = ctx.app.clone();
        let _ = app.run_on_main_thread(move || {
            if Instant::now() >= deadline {
                return;
            }
            let view = active_view(&ctx, &page, &media);
            let Some(view) = view else {
                return;
            };
            let args =
                serde_json::json!({"page": page, "mode": "detail_tags", "read": true, "key": key});
            let callback = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
                if Instant::now() >= deadline || active_view(&ctx, &page, &media).is_none() {
                    return Ok(());
                }
                if result.is_ok() && json.len() <= 32 * 1024 {
                    if let Ok(tags) = serde_json::from_str::<Vec<String>>(&json) {
                        if !tags.is_empty() {
                            submit(&ctx, page.clone(), media.clone(), None, tags, false);
                        }
                        return Ok(());
                    }
                }
                if Instant::now() < deadline {
                    poll(
                        ctx.clone(),
                        page.clone(),
                        media.clone(),
                        key.clone(),
                        deadline,
                    );
                }
                Ok(())
            }));
            let _ = script(&view, args, &callback);
        });
    });
}
