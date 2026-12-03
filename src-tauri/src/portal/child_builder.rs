// 职责：把已验证环境交给真实 Tauri WebviewBuilder，并以隐藏空白页引导。
// 输入：工作区／标签／控制器代次与独立 profile 环境。
// 输出：Tauri 独占所有权的 child，初始化完才可访问网络。
use super::{
    webview_host::{self, diagnostic},
    Context, Native,
};
use crate::{
    models::PortalDiagnostic,
    portal::{lifecycle, sniffer},
};
use tauri::{webview::WebviewBuilder, LogicalPosition, LogicalSize, WebviewUrl};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;

pub(super) fn failed(ctx: Context, error: PortalDiagnostic) {
    lifecycle::boot_failed(&ctx, error);
}

pub(super) fn schedule(
    ctx: Context,
    env: ICoreWebView2Environment,
) -> Result<(), PortalDiagnostic> {
    // Stage the !Send COM environment on its owning STA; dispatch only the label and context.
    let generation = ctx.generation;
    ENVIRONMENTS.with_borrow_mut(|items| items.insert(generation, env));
    tauri::async_runtime::spawn(async move {
        let app = ctx.app.clone();
        let _ = app.run_on_main_thread(move || {
            let env = ENVIRONMENTS.with_borrow_mut(|items| items.remove(&generation));
            if !lifecycle::building(&ctx) {
                lifecycle::closed(&ctx);
                return;
            }
            if let Some(env) = env {
                if let Err(error) = build(ctx.clone(), env) {
                    failed(ctx, error);
                }
            }
        });
    });
    Ok(())
}

thread_local! {
    static ENVIRONMENTS: std::cell::RefCell<std::collections::BTreeMap<u64, ICoreWebView2Environment>> = const {
        std::cell::RefCell::new(std::collections::BTreeMap::new())
    };
}

fn build(ctx: Context, env: ICoreWebView2Environment) -> Result<(), PortalDiagnostic> {
    let host = webview_host::create(&ctx)?;
    let url = url::Url::parse("about:blank").expect("bootstrap URL");
    let keys = std::sync::Arc::new(sniffer::receipt::Keys::new()?);
    let probe = sniffer::native::script(&ctx.tab_id, &keys.uplink, &keys.public());
    let script = format!("{};\n{probe}", super::webview_filter::CLEANUP);
    let nav = ctx.clone();
    let label = format!("portal-web-{}-{}", ctx.tab_id, ctx.generation);
    let builder = WebviewBuilder::new(label, WebviewUrl::External(url))
        .with_environment(env)
        .focused(false)
        .disable_drag_drop_handler()
        .devtools(ctx.config.smoke_cdp_port.is_some())
        .initialization_script(script)
        .on_navigation(move |url| lifecycle::allow_navigation(&nav, url.as_str()));
    // Dispatched from a fresh event-loop turn, never sync IPC or a COM callback.
    // Tauri owns both the Wry view and its one controller; COM references only service hooks.
    let child = match host.add_child(builder, LogicalPosition::new(0, 0), LogicalSize::new(1, 1)) {
        Ok(child) => child,
        Err(error) => {
            lifecycle::host_failed(&ctx, diagnostic("controller_create", error));
            webview_host::destroy(&host);
            return Ok(());
        }
    };
    let owner = child.clone();
    let child_host = host.clone();
    let identity = ctx.clone();
    if let Err(error) = child.with_webview(move |platform| {
        if !lifecycle::building(&identity) {
            webview_host::destroy(&child_host);
            return;
        }
        let result = Native::attach(owner, child_host.clone(), platform, &identity, keys);
        match result {
            Ok(native) => lifecycle::attached(&identity, native),
            Err(error) => {
                lifecycle::host_failed(&identity, error);
                webview_host::destroy(&child_host);
            }
        }
    }) {
        lifecycle::host_failed(&ctx, diagnostic("controller_attach", error));
        webview_host::destroy(&host);
    }
    Ok(())
}
