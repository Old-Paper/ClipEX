// 职责：只吸收已校验同源证书请求的受限原始字节。
// 输入：当前原生尝试、站点、异步脚本的单次结果。
// 输出：通过原生格式与素材校验后提交到私有暂存。
use std::time::Instant;

use base64::{engine::general_purpose::STANDARD, Engine};
use tauri::Manager;
use url::Url;
use webview2_com::{ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2};

use super::super::Context;
use super::{current, script, Attempt};
use crate::{
    models::CERTIFICATE_MAX_BYTES,
    portal::{
        self, certificate, lifecycle,
        transfer::{FinishedDownload, PageMetadata},
    },
};

const MAX_JSON: usize = CERTIFICATE_MAX_BYTES.div_ceil(3) * 4 + 2;

fn key(attempt: &Attempt) -> String {
    format!("__clipex_cert_{}", attempt.token.simple())
}

pub(super) fn start(view: &ICoreWebView2, attempt: &Attempt, url: &Url, dialog: bool) {
    let ms = attempt
        .deadline
        .saturating_duration_since(Instant::now())
        .as_millis();
    if ms == 0 {
        return;
    }
    let callback = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
    let _ = script(
        view,
        serde_json::json!({
            "page": attempt.source, "mode": "link", "href": url, "key": key(attempt),
            "dialog": dialog, "ms": ms as u64, "limit": CERTIFICATE_MAX_BYTES,
        }),
        &callback,
    );
}

pub(super) fn read(ctx: &Context, view: &ICoreWebView2, attempt: &Attempt) {
    let app = ctx.clone();
    let token = attempt.token;
    let callback = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
        if result.is_ok() && json != "null" {
            if let Some((attempt, _)) = current(&app, token) {
                super::mark_done(token);
                accept(&app, &attempt, &json);
            }
        }
        Ok(())
    }));
    let _ = script(
        view,
        serde_json::json!({
            "page": attempt.source, "mode": "result", "key": key(attempt),
        }),
        &callback,
    );
}

fn accept(ctx: &Context, attempt: &Attempt, json: &str) {
    if json.len() > MAX_JSON {
        return;
    }
    let Ok(encoded) = serde_json::from_str::<String>(json) else {
        return;
    };
    let Ok(bytes) = STANDARD.decode(encoded) else {
        return;
    };
    let Some((site, page_url)) = lifecycle::download_source(ctx.generation) else {
        return;
    };
    if page_url != attempt.source.as_str() {
        return;
    }
    let Ok(parsed) = certificate::parse(&bytes, "", &page_url, None) else {
        return;
    };
    if parsed.asset_id != attempt.media.source_id() {
        return;
    }
    let Some(seq) = lifecycle::document_seq(ctx.generation) else {
        return;
    };
    let app = &ctx.app;
    let Ok(path) = app.state::<portal::Portal>().allocate_stage() else {
        return;
    };
    if std::fs::write(&path, bytes).is_err() {
        portal::abandoned(app, &path);
        return;
    }
    portal::finished(
        app,
        (ctx.generation, seq),
        FinishedDownload {
            site,
            page_url,
            suggested_name: format!("pixabay-license-{}.txt", attempt.media.source_id()),
            path,
            metadata: PageMetadata {
                automatic_certificate_asset_id: Some(attempt.media.source_id().to_owned()),
                ..Default::default()
            },
            mock: ctx.config.mock.is_some(),
        },
    );
}
