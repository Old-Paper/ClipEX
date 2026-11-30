// 职责：限制外部导航、权限和弹窗，并同步轻量标签快照。
// 输入：原生 WebView2 事件、经过隔离的运行配置和生命周期代数。
// 输出：导航决策及当前标签的已提交 URL、标题与故障诊断。
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BasicAuthenticationRequestedEventHandler, DocumentTitleChangedEventHandler,
    LaunchingExternalUriSchemeEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, SaveAsUIShowingEventHandler,
    SourceChangedEventHandler,
};
use windows::{core::Interface, Win32::Foundation::E_NOINTERFACE};

use super::{
    webview_download_navigation::DownloadNavigation,
    webview_filter::{allowed_page, read_text},
    webview_pixabay, Context,
};
use crate::{
    models::PortalDiagnostic,
    portal::{
        diagnostics::{hresult, issue, navigation, warning},
        lifecycle,
    },
};

type DiagnosticResult = Result<(), PortalDiagnostic>;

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
    lifecycle::commit(ctx, id, url.into(), title);
    Ok(())
}

fn blocked_navigation() -> PortalDiagnostic {
    issue(
        "navigation_policy",
        "blocked_url",
        "网页地址或重定向地址不符合素材网安全规则。",
    )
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
        let diagnostic = match read_text(|raw| args.Uri(raw)) {
            Ok(uri) => match allowed_page(&ctx.config, &uri) {
                Some(url) if lifecycle::navigation_starting(&ctx, id, url.as_str()) => {
                    webview_pixabay::navigation_start(ctx.generation, &url);
                    tracker.started(id, url);
                    return Ok(());
                }
                Some(_) => None, // Intentional stale/unowned cancellation.
                None => Some(blocked_navigation()),
            },
            Err(error) => Some(hresult("navigation_uri", error)),
        };
        if let Err(error) = args.SetCancel(true) {
            lifecycle::browser_failed(&ctx, hresult("cancel_navigation", error));
        } else if let Some(diagnostic) = diagnostic {
            tracker.finish(id);
            lifecycle::navigation_failed(&ctx, id, diagnostic);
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
            Err(navigation(status.0))
        })();
        if let Err(diagnostic) = outcome {
            tracker.finish(id);
            lifecycle::navigation_failed(&ctx, id, diagnostic);
        }
        Ok(())
    }))
}

fn installed(stage: &str, result: windows::core::Result<()>) -> DiagnosticResult {
    result.map_err(|error| hresult(stage, error))
}

pub(super) fn install(
    view: &ICoreWebView2,
    ctx: Context,
    tracker: DownloadNavigation,
) -> DiagnosticResult {
    let navigate = start_navigation(&ctx, &tracker);
    let complete = complete_navigation(&ctx, tracker);
    let config = ctx.config.clone();
    let frames = NavigationStartingEventHandler::create(Box::new(move |_, args| unsafe {
        if let Some(args) = args {
            let allowed = read_text(|raw| args.Uri(raw)).is_ok_and(|uri| {
                matches!(uri.as_str(), "about:blank" | "about:srcdoc")
                    || allowed_page(&config, &uri).is_some()
            });
            if !allowed {
                args.SetCancel(true)?;
            }
        }
        Ok(())
    }));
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
    let page = ctx.clone();
    let popup = NewWindowRequestedEventHandler::create(Box::new(move |_, args| unsafe {
        if let Some(args) = args {
            args.SetHandled(true)?;
            let mut user = false.into();
            args.IsUserInitiated(&mut user)?;
            if user.as_bool() && !webview_pixabay::suppress_popup(page.generation) {
                let uri = read_text(|raw| args.Uri(raw))?;
                if let Some(url) = allowed_page(&page.config, &uri) {
                    lifecycle::follow_popup(&page, url.into());
                }
            }
        }
        Ok(())
    }));
    let permission = PermissionRequestedEventHandler::create(Box::new(|_, args| unsafe {
        if let Some(args) = args {
            args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
        }
        Ok(())
    }));
    let failed = ProcessFailedEventHandler::create(Box::new(move |_, args| unsafe {
        if let Some(args) = args {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
            match args.ProcessFailedKind(&mut kind) {
                Ok(()) if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                    lifecycle::browser_failed(
                        &ctx,
                        issue(
                            "browser_process",
                            "browser_process_exited",
                            "WebView2 浏览器进程已退出。请重试。",
                        ),
                    );
                }
                Err(error) => {
                    lifecycle::browser_failed(&ctx, hresult("browser_process_kind", error))
                }
                _ => {}
            }
        }
        Ok(())
    }));
    unsafe {
        installed(
            "navigation_starting_handler",
            view.add_NavigationStarting(&navigate, &mut 0),
        )?;
        installed(
            "navigation_completed_handler",
            view.add_NavigationCompleted(&complete, &mut 0),
        )?;
        installed(
            "frame_navigation_handler",
            view.add_FrameNavigationStarting(&frames, &mut 0),
        )?;
        installed(
            "source_changed_handler",
            view.add_SourceChanged(&source, &mut 0),
        )?;
        installed(
            "title_changed_handler",
            view.add_DocumentTitleChanged(&title, &mut 0),
        )?;
        installed("popup_handler", view.add_NewWindowRequested(&popup, &mut 0))?;
        installed(
            "permission_handler",
            view.add_PermissionRequested(&permission, &mut 0),
        )?;
        installed(
            "process_failed_handler",
            view.add_ProcessFailed(&failed, &mut 0),
        )?;
        install_extra_hooks(view)
    }
}

unsafe fn install_extra_hooks(view: &ICoreWebView2) -> DiagnosticResult {
    let auth = BasicAuthenticationRequestedEventHandler::create(Box::new(|_, args| unsafe {
        if let Some(args) = args {
            args.SetCancel(true)?;
        }
        Ok(())
    }));
    let scheme = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| unsafe {
        if let Some(args) = args {
            args.SetCancel(true)?;
        }
        Ok(())
    }));
    let basic: ICoreWebView2_10 = view
        .cast()
        .map_err(|error| hresult("basic_auth_interface", error))?;
    let external: ICoreWebView2_18 = view
        .cast()
        .map_err(|error| hresult("external_scheme_interface", error))?;
    installed(
        "basic_auth_handler",
        basic.add_BasicAuthenticationRequested(&auth, &mut 0),
    )?;
    installed(
        "external_scheme_handler",
        external.add_LaunchingExternalUriScheme(&scheme, &mut 0),
    )?;
    let save = match view.cast::<ICoreWebView2_25>() {
        Ok(save) => save,
        Err(error) if error.code() == E_NOINTERFACE => {
            warning(&hresult("save_as_interface", error));
            return Ok(()); // The SaveAs UI hook is optional; the core blocking handlers stay installed.
        }
        Err(error) => return Err(hresult("save_as_interface", error)),
    };
    let save_ui = SaveAsUIShowingEventHandler::create(Box::new(|_, args| unsafe {
        if let Some(args) = args {
            args.SetCancel(true)?;
        }
        Ok(())
    }));
    installed(
        "save_as_handler",
        save.add_SaveAsUIShowing(&save_ui, &mut 0),
    )
}
