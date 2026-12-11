// 职责：限制外部导航、权限和弹窗，并同步轻量标签快照。
// 输入：原生 WebView2 事件、经过隔离的运行配置和生命周期代数。
// 输出：导航决策及当前标签的已提交 URL、标题与故障诊断。
use super::child_security::{event, Hooks};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    DocumentTitleChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, SourceChangedEventHandler,
};

use super::{
    webview_download_navigation::DownloadNavigation,
    webview_filter::{allowed_page, read_text},
    webview_pixabay,
    webview_popup_policy::blocked_navigation,
    Context,
};
use crate::{
    models::PortalDiagnostic,
    portal::{
        diagnostics::{hresult, issue, warning},
        lifecycle, url_policy,
    },
};
use windows::core::Interface;

type DiagnosticResult = Result<(), PortalDiagnostic>;

fn should_commit_http_response(web_error_status: i32, http_status: i32) -> bool {
    web_error_status == COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN.0 && (400..=599).contains(&http_status)
}

fn http_status_code(args: &ICoreWebView2NavigationCompletedEventArgs) -> i32 {
    let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() else {
        return 0;
    };
    let mut code = 0;
    if unsafe { args2.HttpStatusCode(&mut code) }.is_ok() {
        code
    } else {
        0
    }
}

fn snapshot(ctx: &Context, view: Option<ICoreWebView2>, id: Option<u64>) -> DiagnosticResult {
    let view = view.ok_or_else(|| {
        issue(
            "navigation_source",
            "missing_view",
            "WebView2 未返回当前网页。",
        )
    })?;
    let source = read_text(|raw| unsafe { view.Source(raw) })
        .map_err(|error| hresult("navigation_source", error))?;
    let Some(url) = allowed_page(&ctx.config, &source) else {
        return if id.is_some() {
            Err(blocked_navigation())
        } else {
            Ok(())
        };
    };
    let title = read_text(|raw| unsafe { view.DocumentTitle(raw) })
        .map_err(|error| hresult("navigation_title", error))?;
    let (mut back, mut forward) = (false.into(), false.into());
    unsafe {
        view.CanGoBack(&mut back)
            .and_then(|()| view.CanGoForward(&mut forward))
    }
    .map_err(|error| hresult("navigation_history", error))?;
    lifecycle::commit(
        ctx,
        id,
        url.into(),
        title,
        (back.as_bool(), forward.as_bool()),
    );
    Ok(())
}

fn start_navigation(
    ctx: &Context,
    tracker: &DownloadNavigation,
) -> ICoreWebView2NavigationStartingEventHandler {
    let ctx = ctx.clone();
    let tracker = tracker.clone();
    NavigationStartingEventHandler::create(Box::new(move |_, args| unsafe {
        let Some(args) = args else { return Ok(()) };
        let mut id = 0;
        if let Err(error) = args.NavigationId(&mut id) {
            let _ = args.SetCancel(true);
            lifecycle::browser_failed(&ctx, hresult("navigation_id", error));
            return Ok(());
        }
        let mut redirected = false.into();
        if let Err(error) = args.IsRedirected(&mut redirected) {
            args.SetCancel(true)?;
            lifecycle::browser_failed(&ctx, hresult("navigation_redirect", error));
            return Ok(());
        }
        match read_text(|raw| args.Uri(raw)) {
            Ok(uri) => match allowed_page(&ctx.config, &uri) {
                Some(url) => {
                    if webview_pixabay::cancel_unexpected_auto_navigation(ctx.generation, &url) {
                        let _ = args.SetCancel(true);
                        tracker.finish(id);
                        lifecycle::cancel_pending_navigation(&ctx, id, None);
                        return Ok(());
                    }
                    if lifecycle::navigation_starting(
                        &ctx,
                        id,
                        url.as_str(),
                        redirected.as_bool(),
                    ) {
                        if !redirected.as_bool() {
                            url_policy::clear_navigation_note();
                        }
                        tracker.started(id, url);
                        return Ok(());
                    }
                    let _ = args.SetCancel(true);
                }
                None if lifecycle::has_committed(&ctx) => {
                    let _ = args.SetCancel(true);
                    tracker.finish(id);
                    lifecycle::cancel_pending_navigation(
                        &ctx,
                        id,
                        Some("已拦截外部推广或不受支持的跳转链接。".into()),
                    );
                }
                None => {
                    if let Err(error) = args.SetCancel(true) {
                        lifecycle::browser_failed(&ctx, hresult("cancel_navigation", error));
                    } else {
                        tracker.finish(id);
                        lifecycle::navigation_failed(&ctx, id, blocked_navigation());
                    }
                }
            },
            Err(error) => {
                if let Err(cancel_err) = args.SetCancel(true) {
                    lifecycle::browser_failed(&ctx, hresult("cancel_navigation", cancel_err));
                } else {
                    tracker.finish(id);
                    lifecycle::navigation_failed(&ctx, id, hresult("navigation_uri", error));
                }
            }
        }
        Ok(())
    }))
}

fn complete_navigation(
    ctx: &Context,
    tracker: DownloadNavigation,
) -> ICoreWebView2NavigationCompletedEventHandler {
    let ctx = ctx.clone();
    NavigationCompletedEventHandler::create(Box::new(move |view, args| unsafe {
        let Some(args) = args else { return Ok(()) };
        let mut id = 0;
        if let Err(error) = args.NavigationId(&mut id) {
            lifecycle::browser_failed(&ctx, hresult("navigation_id", error));
            return Ok(());
        }
        let outcome = (|| {
            let mut success = false.into();
            args.IsSuccess(&mut success)
                .map_err(|error| hresult("navigation_success", error))?;
            if success.as_bool() {
                tracker.finish(id);
                return snapshot(&ctx, view, Some(id));
            }
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
            args.WebErrorStatus(&mut status)
                .map_err(|error| hresult("navigation_error_status", error))?;
            if tracker.resolve_interrupt(&ctx, id, status) {
                return Ok(());
            }
            let http_status = http_status_code(&args);
            if should_commit_http_response(status.0, http_status) {
                // Keep real HTTP 4xx/5xx documents (e.g. Cloudflare 403/503 challenge, 429, 404)
                // live so Turnstile/JS challenges can finish and browser history stays usable.
                tracker.finish(id);
                return snapshot(&ctx, view, Some(id));
            }
            Err(url_policy::diagnose_navigation(ctx.generation, status.0))
        })();
        if let Err(diagnostic) = outcome {
            tracker.finish(id);
            lifecycle::navigation_failed(&ctx, id, diagnostic);
        }
        Ok(())
    }))
}

pub(super) fn install(
    view: &ICoreWebView2,
    ctx: Context,
    tracker: DownloadNavigation,
    hooks: &mut Hooks,
) -> DiagnosticResult {
    let navigate = start_navigation(&ctx, &tracker);
    let complete = complete_navigation(&ctx, tracker);
    let page = ctx.clone();
    let source = SourceChangedEventHandler::create(Box::new(move |view, args| {
        if let (Some(view), Some(args)) = (&view, args) {
            let mut fresh = false.into();
            unsafe {
                args.IsNewDocument(&mut fresh)?;
            }
            let raw = read_text(|text| unsafe { view.Source(text) })?;
            webview_pixabay::source_changed(page.generation, &raw, fresh.as_bool());
        }
        if let Err(diagnostic) = snapshot(&page, view, None) {
            warning(&diagnostic);
        }
        Ok(())
    }));
    let page = ctx.clone();
    let title = DocumentTitleChangedEventHandler::create(Box::new(move |view, _| {
        if let Err(diagnostic) = snapshot(&page, view, None) {
            warning(&diagnostic);
        }
        Ok(())
    }));
    unsafe {
        event!(
            hooks,
            view,
            add_NavigationStarting,
            remove_NavigationStarting,
            navigate
        );
        event!(
            hooks,
            view,
            add_NavigationCompleted,
            remove_NavigationCompleted,
            complete
        );
        event!(hooks, view, add_SourceChanged, remove_SourceChanged, source);
        event!(
            hooks,
            view,
            add_DocumentTitleChanged,
            remove_DocumentTitleChanged,
            title
        );
        super::webview_boot::monitor_process(view, ctx, hooks)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::should_commit_http_response;

    #[test]
    fn commits_real_http_error_documents_but_fails_transport_errors() {
        for status in [401, 403, 404, 429, 500, 502, 503] {
            assert!(should_commit_http_response(0, status), "HTTP {status}");
        }
        assert!(!should_commit_http_response(0, 0));
        assert!(!should_commit_http_response(12, 0));
        assert!(!should_commit_http_response(13, 403));
    }
}
