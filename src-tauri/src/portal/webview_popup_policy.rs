// 职责：处理受信用户弹窗并拒绝原生权限与外部动作。
// 输入：当前隔离 child 的弹窗和权限事件。
// 输出：注册表新标签或本地拒绝，从不派发系统窗口。
use super::child_security::{event, Hooks};
use super::{
    webview_filter::{allowed_page, read_text},
    webview_pixabay, Context,
};
use crate::{
    models::PortalDiagnostic,
    portal::{
        diagnostics::{hresult, issue, warning},
        lifecycle,
    },
};
use webview2_com::{
    BasicAuthenticationRequestedEventHandler, LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, SaveAsUIShowingEventHandler,
};
use windows::{core::Interface, Win32::Foundation::E_NOINTERFACE};

pub(super) unsafe fn install(
    view: &ICoreWebView2,
    ctx: Context,
    hooks: &mut Hooks,
) -> Result<(), PortalDiagnostic> {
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
    event!(
        hooks,
        view,
        add_FrameNavigationStarting,
        remove_FrameNavigationStarting,
        frames
    );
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
