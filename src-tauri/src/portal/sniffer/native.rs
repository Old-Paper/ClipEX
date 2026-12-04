// 职责：把已提交的 WebView2 文档绑定到原生嗅探消息与回执。
// 输入：当前标签控制器、来源、代次、握手挑战和前台真实输入。
// 输出：同一子视图的原生回执以及独立媒体观测，不开放 Tauri IPC。
use serde_json::{json, Value};
use std::sync::Arc;
use super::receipt::Keys;
use tauri::{AppHandle, Manager};
use webview2_com::{CoTaskMemPWSTR, Microsoft::Web::WebView2::Win32::*, WebMessageReceivedEventHandler};
use windows::core::{PCWSTR, PWSTR};
use windows_sys::Win32::Foundation::HWND;

use super::{bucket::Bucket, emit, input_grant::InputGrant, message::{self, Report}, stale};
use crate::{models::{PortalDiagnostic, PortalDirectRequest, PortalJobState, PortalJobStatus}, portal::{
    diagnostics::{hresult, io}, lifecycle, webview_win::{read_source, Context}, Portal,
}};

pub(in crate::portal) use super::probe_script::script;

pub(in crate::portal) struct Registration {
    keys: Arc<Keys>,
    handler: i64,
    input: std::rc::Rc<InputGrant>,
}

impl Registration {
    pub fn post(&self, view: &ICoreWebView2, payload: &Value) { post(view, &self.keys, payload); }

    pub fn detach(&self, view: &ICoreWebView2) {
        self.revoke_input();
        let _ = unsafe { view.remove_WebMessageReceived(self.handler) };
    }

    pub fn revoke_input(&self) {
        self.input.revoke();
    }
}

pub(in crate::portal) fn install(
    view: &ICoreWebView2, ctx: Context, keys: Arc<Keys>, host: HWND,
) -> Result<Registration, PortalDiagnostic> {
    let input = std::rc::Rc::new(InputGrant::install(host)
        .map_err(|error| io("sniffer_input", error))?);
    let grant = input.clone();
    let auth = keys.clone();
    let received = WebMessageReceivedEventHandler::create(Box::new(move |view, args| {
        if let (Some(view), Some(args)) = (view, args) {
            receive(&view, &args, &ctx, &auth, &grant);
        }
        Ok(())
    }));
    let mut handler = 0;
    unsafe { view.add_WebMessageReceived(&received, &mut handler) }
        .map_err(|error| hresult("sniffer_message", error))?;
    Ok(Registration { keys, handler, input })
}

pub(in crate::portal) fn committed(ctx: &Context) {
    let Some(page) = lifecycle::sniffer_document(ctx).and_then(|raw| message::network_url(&raw)) else { return; };
    super::invalidate(&ctx.app, &ctx.tab_id, ctx.generation, false);
    let nonce = uuid::Uuid::new_v4().to_string();
    ctx.app.state::<Portal>().sniffer.lock().unwrap().challenges.insert(
        ctx.tab_id.clone(), (ctx.generation, nonce.clone(), page.clone()),
    );
    lifecycle::sniffer_post(&ctx.app, &ctx.tab_id, ctx.generation,
        &json!({"v":2,"kind":"challenge","tab_id":ctx.tab_id,"nav_nonce":nonce,"page":page.as_str()}));
}

pub(super) fn rehandshake(app: &AppHandle, tab: &str, generation: u64, old_epoch: &str) {
    let app = app.clone();
    let run = app.clone();
    let tab = tab.to_owned();
    let payload = json!({"v":2,"kind":"rehandshake","tab_id":tab,"epoch":old_epoch});
    let _ = run.run_on_main_thread(move || lifecycle::sniffer_post(&app, &tab, generation, &payload));
}

fn bounded_message(args: &ICoreWebView2WebMessageReceivedEventArgs) -> Option<String> {
    let mut raw = PWSTR::null();
    let result = unsafe { args.TryGetWebMessageAsString(&mut raw) };
    let owned = CoTaskMemPWSTR::from(raw);
    result.ok()?;
    let ptr = owned.as_ref().as_pcwstr().0;
    if ptr.is_null() { return None; }
    for len in 0..=message::MAX_MESSAGE_BYTES {
        if unsafe { *ptr.add(len) } == 0 {
            return String::from_utf16(unsafe { std::slice::from_raw_parts(ptr, len) }).ok();
        }
    }
    None
}

fn receive(view: &ICoreWebView2, args: &ICoreWebView2WebMessageReceivedEventArgs, ctx: &Context, keys: &Keys, input: &InputGrant) -> Option<()> {
    let tab = &ctx.tab_id;
    let page = message::network_url(&lifecycle::sniffer_document(ctx)?)?;
    let sender = message::network_url(&read_source(|raw| unsafe { args.Source(raw) }).ok()?)?;
    let source = message::network_url(&read_source(|raw| unsafe { view.Source(raw) }).ok()?)?;
    if !message::same_document(&source, &page) { return None; }
    let text = bounded_message(args)?;
    let msg = message::decode(&keys.uplink, tab, &text, &sender, &page)?;
    let portal = ctx.app.state::<Portal>();
    let mut state = portal.sniffer.lock().unwrap();
    let (generation, nonce, challenged) = state.challenges.get(tab)?;
    if *generation != ctx.generation || *nonce != msg.nav_nonce || !message::same_document(challenged, &page) { return None; }
    if matches!(msg.report, Report::Hello) {
        let nonce = nonce.clone();
        let existing = state.buckets.contains_key(tab);
        let bucket = state.buckets.entry(tab.clone()).or_insert_with(|| Bucket::new(ctx.generation, msg.doc.clone(), page));
        if bucket.doc != msg.doc || !bucket.rate_limit() { return None; }
        let enabled = permits_page_quick(ctx, &bucket.page);
        let ready = json!({"v":2,"kind":"ready","tab_id":tab,"doc_id":bucket.doc,"epoch":bucket.epoch,"nav_nonce":nonce,"quick_enabled":enabled});
        let change = (!existing).then(|| bucket.change(tab, true));
        drop(state);
        post(view, keys, &ready);
        if let Some(change) = change { emit(&ctx.app, change); }
        return Some(());
    }
    let bucket = state.buckets.get_mut(tab)?;
    if bucket.doc != msg.doc || msg.epoch.as_deref() != Some(&bucket.epoch) || !bucket.rate_limit() { return None; }
    let changed = match msg.report {
        Report::Hello => unreachable!(),
        Report::Media(items) => bucket.observe(items),
        Report::Primary(key) => bucket.primary(key),
        Report::Status(id) => {
            // Read-only recovery: same committed top document, no new grant or job.
            let epoch = bucket.epoch.clone();
            let status = state.ledger.status(tab, &epoch, &id);
            drop(state);
            if let Some(status) = status {
                job_feedback(view, keys, &status);
            }
            return Some(());
        }
        Report::Quick { id, item } => {
            let (epoch, after) = (bucket.epoch.clone(), bucket.input_after);
            drop(state);
            quick(view, keys, ctx, input, after, epoch, id, item, &page);
            return Some(());
        }
    };
    let change = changed.then(|| bucket.change(tab, true));
    drop(state);
    if let Some(change) = change { emit(&ctx.app, change); }
    Some(())
}

// The identical release binary is qualified in a closed fixture before desktop promotion.
// Generic loopback mocks never gain the page-initiated save capability.
fn permits_page_quick(ctx: &Context, page: &url::Url) -> bool {
    (!ctx.config.isolated || ctx.config.phase4_fixture.is_some())
        && super::quick_policy::site(page).is_some()
}

fn quick(view: &ICoreWebView2, keys: &Keys, ctx: &Context, input: &InputGrant, after: std::time::Instant, epoch: String, id: String, item: message::Observation, page: &url::Url) {
    let report_error = |error: crate::models::IpcError| {
        job_feedback(view, keys, &PortalJobStatus {
            tab_id: ctx.tab_id.clone(), epoch: epoch.clone(), request_id: id.clone(),
            state: PortalJobState::Failed, asset_id: None,
            code: Some(error.code), message: Some(error.message),
        });
    };
    use crate::models::IpcError;
    if !permits_page_quick(ctx, page) {
        return report_error(IpcError::new("sniffer_quick_disabled", "网页快捷保存尚未启用，请使用素材抽屉。"));
    }
    if !lifecycle::sniffer_active(ctx) { return report_error(stale()); }
    let portal = ctx.app.state::<Portal>();
    let state = portal.sniffer.lock().unwrap();
    if let Some(status) = state.ledger.status(&ctx.tab_id, &epoch, &id) {
        drop(state);
        return job_feedback(view, keys, &status);
    }
    let target = state.target_revision(&ctx.tab_id);
    drop(state);
    let offline_fixture = ctx.config.phase4_fixture.as_ref()
        .is_some_and(|fixture| fixture.allows_automated_input(page.as_str()));
    if !offline_fixture && !input.consume(after) {
        return report_error(IpcError::new("sniffer_no_input", "未确认来自当前子视图的真实点击或键盘操作，请重试。"));
    }
    if !super::quick_policy::check(page, &item) {
        return report_error(IpcError::new("sniffer_not_media", "本站媒体地址无法安全确认，请重新选择。"));
    }
    let target_rev = match target { Ok(rev) => rev, Err(error) => return report_error(error) };
    let request = PortalDirectRequest { tab_id: ctx.tab_id.clone(), epoch: epoch.clone(), key: item.key.clone(), target_rev, request_id: id.clone() };
    let app = ctx.app.clone();
    let generation = ctx.generation;
    if let Err(error) = super::jobs::quick(&ctx.app, request, item, move |status| {
        let ui = app.clone();
        let _ = app.run_on_main_thread(move || {
            if ui.state::<Portal>().sniffer.lock().unwrap().bucket(&status.tab_id, &status.epoch).is_ok() {
                lifecycle::sniffer_post(&ui, &status.tab_id, generation, &job_message(&status));
            }
        });
    }) { report_error(error); }
}

fn job_feedback(view: &ICoreWebView2, keys: &Keys, status: &PortalJobStatus) {
    post(view, keys, &job_message(status));
}

fn job_message(status: &PortalJobStatus) -> Value {
    json!({"v":2,"kind":"job","tab_id":status.tab_id,"status":status})
}

fn post(view: &ICoreWebView2, keys: &Keys, payload: &Value) {
    let Some(packet) = keys.seal(payload) else { return; };
    let wide: Vec<u16> = packet.encode_utf16().chain([0]).collect();
    let _ = unsafe { view.PostWebMessageAsString(PCWSTR(wide.as_ptr())) };
}
