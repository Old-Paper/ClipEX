// 职责：处理受信用户弹窗并拒绝原生权限与外部动作。
// 输入：当前隔离 child 的弹窗和权限事件。
// 输出：注册表新标签或本地拒绝，从不派发系统窗口。
use super::child_security::{event, Hooks};
use super::{
    webview_filter::{allowed_page, read_text},
    webview_pixabay, Context,
};
use crate::{
    models::{MediaType, PortalDiagnostic},
    portal::{
        diagnostics::{hresult, issue, warning},
        lifecycle, url_policy,
    },
};
use webview2_com::{
    BasicAuthenticationRequestedEventHandler, LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, SaveAsUIShowingEventHandler,
};
use windows::{
    core::{Interface, PCWSTR},
    Win32::Foundation::E_NOINTERFACE,
};

fn is_direct_download_popup(url: &url::Url) -> bool {
    if url.host_str() == Some("cdn.pixabay.com") {
        return true;
    }
    let path_is_download = url.path_segments().into_iter().flatten().any(|seg| {
        seg.eq_ignore_ascii_case("download") || seg.eq_ignore_ascii_case("downloads")
    });
    let query_is_attachment = url.query_pairs().any(|(k, _)| {
        k.eq_ignore_ascii_case("attachment") || k.eq_ignore_ascii_case("download")
    });
    let media_ext =
        crate::media::probe::classify(std::path::Path::new(url.path())).0 != MediaType::Other;
    path_is_download || query_is_attachment || media_ext
}

pub(super) unsafe fn install(
    view: &ICoreWebView2,
    ctx: Context,
    hooks: &mut Hooks,
) -> Result<(), PortalDiagnostic> {
    let config = ctx.config.clone();
    let frames = NavigationStartingEventHandler::create(Box::new(move |_, args| unsafe {
        if let Some(args) = args {
            let allowed = read_text(|raw| args.Uri(raw))
                .is_ok_and(|uri| url_policy::subframe(&config, &uri));
            if !allowed {
                args.SetCancel(true)?;
            }
        }
        Ok(())
    }));
    event!(
        hooks,
        view,
        add_FrameNavigationStarting,
        remove_FrameNavigationStarting,
        frames
    );
    let page = ctx.clone();
    let popup = NewWindowRequestedEventHandler::create(Box::new(move |sender, args| unsafe {
        if let Some(args) = args {
            args.SetHandled(true)?;
            let mut user = false.into();
            args.IsUserInitiated(&mut user)?;
            if !webview_pixabay::suppress_popup(page.generation) {
                let uri = read_text(|raw| args.Uri(raw))?;
                if let Some(url) = allowed_page(&page.config, &uri) {
                    if is_direct_download_popup(&url) {
                        if let Some(sender) = sender {
                            let raw: Vec<u16> = url.as_str().encode_utf16().chain([0]).collect();
                            let _ = sender.Navigate(PCWSTR(raw.as_ptr()));
                        }
                    } else if user.as_bool() {
                        lifecycle::follow_popup(&page, url.into());
                    }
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
    event!(
        hooks,
        view,
        add_NewWindowRequested,
        remove_NewWindowRequested,
        popup
    );
    event!(
        hooks,
        view,
        add_PermissionRequested,
        remove_PermissionRequested,
        permission
    );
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
        .map_err(|e| hresult("basic_auth_interface", e))?;
    let external: ICoreWebView2_18 = view
        .cast()
        .map_err(|e| hresult("external_scheme_interface", e))?;
    event!(
        hooks,
        basic,
        add_BasicAuthenticationRequested,
        remove_BasicAuthenticationRequested,
        auth
    );
    event!(
        hooks,
        external,
        add_LaunchingExternalUriScheme,
        remove_LaunchingExternalUriScheme,
        scheme
    );
    let save = match view.cast::<ICoreWebView2_25>() {
        Ok(save) => save,
        Err(e) if e.code() == E_NOINTERFACE => {
            warning(&hresult("save_as_interface", e));
            return Ok(());
        }
        Err(e) => return Err(hresult("save_as_interface", e)),
    };
    let save_ui = SaveAsUIShowingEventHandler::create(Box::new(|_, args| unsafe {
        if let Some(args) = args {
            args.SetCancel(true)?;
        }
        Ok(())
    }));
    event!(
        hooks,
        save,
        add_SaveAsUIShowing,
        remove_SaveAsUIShowing,
        save_ui
    );
    Ok(())
}

pub(super) fn blocked_navigation() -> PortalDiagnostic {
    issue(
        "navigation_policy",
        "blocked_url",
        "网页地址或重定向地址不符合素材网安全规则。",
    )
}
