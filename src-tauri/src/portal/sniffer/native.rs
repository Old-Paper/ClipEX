// 职责：只为隔离的原生 WebView 安装媒体消息及状态反馈。
// 输入：原生消息来源、控制器密钥和当前素材网生命周期。
// 输出：已过滤的媒体观测或 MyInstants 原位反馈，不开放 Tauri IPC。
use tauri::Manager;
use url::Url;
use webview2_com::{
    Microsoft::Web::WebView2::Win32::*, SourceChangedEventHandler, WebMessageReceivedEventHandler,
};
use windows::core::PCWSTR;

use super::{
    jobs,
    message::{self, Report},
    observe,
};
use crate::{
    models::PortalDiagnostic,
    portal::{
        diagnostics::hresult,
        lifecycle,
        webview_win::{read_source, Context},
        Portal,
    },
};

pub(in crate::portal) fn script(token: &str) -> String {
    let token = serde_json::to_string(token).expect("string serialization");
    let probe = include_str!("../../../../src/browser/sniffer/snifferScript.js");
    let pinterest = include_str!("../../../../src/browser/sniffer/pinterestParser.js");
    let myinstants = include_str!("../../../../src/browser/sniffer/myinstantsAdapter.js");
    format!("(() => {{ const token = {token};\n{pinterest}\n{myinstants}\n{probe}\ninstallSniffer(token); }})();")
}

pub(in crate::portal) fn install(
    view: &ICoreWebView2,
    ctx: Context,
    token: String,
) -> Result<(), PortalDiagnostic> {
    let source_ctx = ctx.clone();
    let source = SourceChangedEventHandler::create(Box::new(move |view, _| {
        if let Some(view) = view {
            if let Ok(raw) = read_source(|value| unsafe { view.Source(value) }) {
                let portal = source_ctx.app.state::<Portal>();
                let mut state = portal.sniffer.lock().unwrap();
                if state.page.as_ref().is_some_and(|page| page.as_str() != raw) {
                    state.reset(None);
                    state.changed(&source_ctx.app);
                }
            }
        }
        Ok(())
    }));
    let received = WebMessageReceivedEventHandler::create(Box::new(move |view, args| {
        let (Some(view), Some(args)) = (view, args) else {
            return Ok(());
        };
        if !lifecycle::sniffer_active(ctx.generation) {
            return Ok(());
        }
        let parse = |candidate: String| super::super::url_policy::page(&ctx.config, &candidate);
        let origin = read_source(|raw| unsafe { args.Source(raw) })
            .ok()
            .and_then(parse);
        let current = read_source(|raw| unsafe { view.Source(raw) })
            .ok()
            .and_then(parse);
        if let (Some(origin), Some(current)) = (origin, current) {
            if let Ok(text) = read_source(|raw| unsafe { args.TryGetWebMessageAsString(raw) }) {
                if let Some(report) = message::decode(&token, &text, &origin, &current) {
                    match report {
                        Report::Media { items } => observe(&ctx.app, current, items),
                        Report::Quick { id, mut items } => {
                            if let Some(item) =
                                items.pop().and_then(message::Observation::normalize)
                            {
                                start_quick(&ctx, &view, current, id, item);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }));
    unsafe {
        view.add_SourceChanged(&source, &mut 0)
            .map_err(|e| hresult("sniffer_source", e))?;
        view.add_WebMessageReceived(&received, &mut 0)
            .map_err(|e| hresult("sniffer_message", e))?;
    }
    Ok(())
}

fn start_quick(
    ctx: &Context,
    view: &ICoreWebView2,
    page: Url,
    id: String,
    item: message::Observation,
) {
    // A trusted click can precede the first batched report.
    observe(&ctx.app, page, Vec::new());
    let epoch = ctx
        .app
        .state::<Portal>()
        .sniffer
        .lock()
        .unwrap()
        .epoch
        .clone();
    feedback(view, &id, "downloading", "");
    let app = ctx.app.clone();
    let generation = ctx.generation;
    tauri::async_runtime::spawn(async move {
        let result = jobs::quick(app.clone(), &epoch, item).await;
        let (status, message) = match result {
            Ok(_) => ("saved", String::new()),
            Err(error) => ("failed", error.message),
        };
        let ui = app.clone();
        let _ = app.run_on_main_thread(move || {
            if ui.state::<Portal>().sniffer.lock().unwrap().epoch == epoch {
                lifecycle::sniffer_feedback(generation, &id, status, &message);
            }
        });
    });
}

pub(in crate::portal) fn feedback(view: &ICoreWebView2, id: &str, state: &str, message: &str) {
    let detail = serde_json::json!({"id":id,"state":state,"message":message});
    let script = format!(
        "window.dispatchEvent(new CustomEvent('clipex:sniffer-status',{{detail:{detail}}}));"
    );
    let script: Vec<u16> = script.encode_utf16().chain([0]).collect();
    let _ = unsafe { view.ExecuteScript(PCWSTR(script.as_ptr()), None) };
}
