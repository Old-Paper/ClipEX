// 职责：在当前 Pixabay 素材文档短时查找并至多点击一次官方证书入口。
// 输入：当前 WebView、已接管媒体的素材 ID、原生导航和下载回调。
// 输出：仅向同源已验证证书下载附加自动吸收标记；失效时静默释放。
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use url::Url;
use uuid::Uuid;
use webview2_com::{ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2};
#[path = "webview_pixabay_fetch.rs"]
mod fetch;
#[path = "webview_pixabay_probe.rs"]
mod probe;
#[path = "webview_pixabay_script.rs"]
mod scripts;
#[path = "webview_pixabay_tag_tasks.rs"]
pub(in crate::portal) mod tag_tasks;
use scripts::script;

use super::{webview_filter::read_text, Context};
use crate::portal::{
    certificate, lifecycle, metadata, pixabay_auto, pixabay_modal::PixabayDownload,
};

const WINDOW: Duration = Duration::from_secs(4);
const INTERVAL: Duration = Duration::from_millis(400);

#[path = "pixabay_tab_state.rs"]
mod tab_state;
use tab_state::{clear, mark_done, reset_certificate, Attempt, Intent};

pub(super) fn detach(generation: u64) {
    tag_tasks::reset(generation);
    reset_certificate(generation);
}

pub(super) fn source_changed(generation: u64, raw: &str, new_document: bool) {
    let changed = tab_state::get(generation, |state| {
        state
            .seen
            .as_ref()
            .is_some_and(|(seen, url)| *seen == generation && (new_document || url.as_str() != raw))
    });
    if changed {
        detach(generation);
    }
}

pub(super) fn cancel_unexpected_auto_navigation(generation: u64, target: &Url) -> bool {
    let outcome = tab_state::get(generation, |state| {
        let attempt = state
            .pending
            .as_ref()
            .filter(|a| a.generation == generation)?;
        let (expected, auto_window) = match &attempt.intent {
            Some(Intent::Link(..) | Intent::Done) | None => (false, false),
            Some(Intent::Button(dialog)) => (
                pixabay_auto::cert_url(
                    &attempt.source,
                    target.as_str(),
                    attempt.media.source_id(),
                    *dialog,
                )
                .is_some(),
                attempt
                    .clicked_at
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(1500)),
            ),
        };
        (!expected).then_some((attempt.token, auto_window))
    });
    if let Some((token, cancel)) = outcome {
        clear(token);
        return cancel;
    }
    false
}

pub(super) fn suppress_popup(generation: u64) -> bool {
    tab_state::get(generation, |state| {
        state.pending.as_ref().is_some_and(|a| {
            a.generation == generation
                && matches!(a.intent, Some(Intent::Button(_) | Intent::Link(..)))
                && Instant::now() < a.deadline
        })
    })
}

pub(super) fn download(generation: u64, source: &Url, raw: &str, filename: &str) -> Option<String> {
    tab_state::edit(generation, |state| {
        let a = state.pending.as_mut().filter(|a| {
            a.generation == generation && a.source == *source && Instant::now() < a.deadline
        })?;
        let valid = match a.intent.as_ref()? {
            Intent::Link(..) | Intent::Done => false, // A declared route uses the isolated fetch result.
            Intent::Button(dialog) => {
                pixabay_auto::cert_url(source, raw, a.media.source_id(), *dialog).is_some()
                    || (certificate::candidate(filename)
                        && pixabay_auto::same_origin(
                            source,
                            raw.strip_prefix("blob:").unwrap_or(raw),
                        )
                        .is_some())
            }
        };
        if valid {
            a.intent = Some(Intent::Done);
        }
        valid.then(|| a.media.source_id().to_owned())
    })
}

pub(super) fn begin(ctx: &Context, view: &ICoreWebView2, source: Url, media: Arc<PixabayDownload>) {
    reset_certificate(ctx.generation);
    let token = Uuid::new_v4();
    let attempt = Attempt {
        token,
        generation: ctx.generation,
        source: source.clone(),
        media,
        deadline: Instant::now() + WINDOW,
        intent: None,
        clicked_at: None,
    };
    tag_tasks::remember(ctx, view, &attempt);
    tab_state::edit(ctx.generation, |state| {
        state.seen = Some((ctx.generation, source));
        state.pending = Some(attempt);
    });
    tab_state::keep(token, view.clone());
    schedule(ctx.clone(), token);
}

fn schedule(ctx: Context, token: Uuid) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(INTERVAL).await;
        let app = ctx.app.clone();
        let _ = app.run_on_main_thread(move || poll(ctx, token));
    });
}

fn current(ctx: &Context, token: Uuid) -> Option<(Attempt, ICoreWebView2)> {
    let now = Instant::now();
    let attempt = tab_state::get(ctx.generation, |state| {
        state
            .pending
            .as_ref()
            .filter(|a| a.token == token && a.generation == ctx.generation && now < a.deadline)
            .cloned()
    })?;
    let view = tab_state::view(token)?;
    let (site, source) = lifecycle::download_source(ctx.generation)?;
    let live = read_text(|raw| unsafe { view.Source(raw) }).ok()?;
    let valid = source == attempt.source.as_str()
        && live == source
        && metadata::is_pixabay(&site, &source, ctx.config.mock.is_some());
    valid.then_some((attempt, view))
}

fn poll(ctx: Context, token: Uuid) {
    let Some((a, view)) = current(&ctx, token) else {
        clear(token);
        return;
    };
    if matches!(a.intent, Some(Intent::Link(..))) {
        fetch::read(&ctx, &view, &a);
    }
    let app = ctx.clone();
    let callback = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
        if result.is_ok() && json.len() <= 32 * 1024 {
            if let Some((a, view)) = current(&app, token) {
                if let Some(intent) = probe::read(&app, &a, &json) {
                    click(&view, &a, intent);
                }
            }
        }
        Ok(())
    }));
    let _ = script(
        &view,
        serde_json::json!({ "page": a.source, "mode": "probe", "id": a.media.source_id() }),
        &callback,
    );
    schedule(ctx, token);
}

fn click(view: &ICoreWebView2, a: &Attempt, intent: Intent) {
    let changed = tab_state::edit(a.generation, |state| {
        state.pending.as_mut().is_some_and(|attempt| {
            if attempt.token != a.token || attempt.intent.is_some() {
                return false;
            }
            if matches!(intent, Intent::Button(_)) {
                attempt.clicked_at = Some(Instant::now());
            }
            attempt.intent = Some(intent.clone());
            true
        })
    });
    if !changed {
        return;
    }
    match intent {
        Intent::Done => {}
        Intent::Link(url, dialog) => fetch::start(view, a, &url, dialog),
        Intent::Button(dialog) => {
            let callback = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
            let _ = script(
                view,
                serde_json::json!({ "page": a.source, "mode": "button", "dialog": dialog }),
                &callback,
            );
        }
    }
}
