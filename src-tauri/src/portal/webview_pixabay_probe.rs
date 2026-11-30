// 职责：将只读弹窗结果交给归档，并挑选至多一个自动证书入口。
// 输入：当前原生尝试和 WebView2 弹窗快照。
// 输出：既有主窗刷新事件及受限的单次取证动作。
use tauri::Manager;

use super::{Attempt, Intent};
use crate::{
    portal::{self, metadata, pixabay_modal::ModalProbe, Portal},
    state::AppState,
};

pub(super) fn read(ctx: &super::Context, attempt: &Attempt, json: &str) -> Option<Intent> {
    let probe: ModalProbe = serde_json::from_str(json).ok()?;
    super::tag_tasks::snapshot(ctx, attempt, json, &probe.source_url);
    if !probe.matches(&attempt.source, attempt.media.source_id()) {
        return None;
    }
    if !probe.author.is_empty() || !probe.source_url.is_empty() {
        let app = ctx.app.clone();
        let page = attempt.source.clone();
        let media = attempt.media.clone();
        let cancel = app.state::<Portal>().window_cancel();
        let json = json.to_owned();
        tauri::async_runtime::spawn_blocking(move || {
            let portal = app.state::<Portal>();
            if cancel.is_cancelled() {
                return;
            }
            let state = app.state::<AppState>();
            let change = portal
                .filing
                .lock()
                .unwrap()
                .apply_pixabay_modal(&state, &media, &page, &json);
            if let Ok(Some(change)) = change {
                portal::notify(&app, change);
            }
        });
    }
    if attempt.intent.is_some() || !ctx.app.state::<Portal>().automatic_certificate_enabled() {
        return None;
    }
    let link = probe.certificate_route(&attempt.source, attempt.media.source_id());
    let button = |dialog| {
        probe
            .routes
            .iter()
            .any(|r| r.href.is_empty() && r.dialog == dialog)
    };
    match link {
        Some((url, true)) => Some(Intent::Link(url, true)),
        _ if button(true) => Some(Intent::Button(true)),
        Some((url, false)) => Some(Intent::Link(url, false)),
        _ if metadata::pixabay_id(&attempt.source).is_some() && button(false) => {
            Some(Intent::Button(false))
        }
        _ => None,
    }
}
