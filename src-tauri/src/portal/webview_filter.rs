// 职责：执行原生请求过滤与素材页的最小样式清理。
// 输入：WebView2 资源 URI、隔离环境的 Mock 源以及固定 CSS 规则。
// 输出：为阻断的请求返回空响应，并隐藏明确识别的站点营销控件。
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, WebResourceRequestedEventHandler};
use windows::{
    core::{w, Interface, PWSTR},
    Win32::System::Com::IStream,
};

use super::child_security::{event, Hooks};
use crate::{
    models::PortalDiagnostic,
    portal::{
        config::PortalConfig,
        diagnostics::{hresult, warning},
        url_policy,
    },
};

// No classes based on generic `search`, `filter`, `play`, or `download` text.
pub(super) const CLEANUP: &str = r#"(() => {
  const selectors = [
    '[data-clipex-mock-ad]', '[data-testid="sponsored-banner"]',
    '[data-testid="sponsored-content"]', '[data-ad-slot]',
    '[aria-label="Sponsored"]', '[aria-label="Sponsored content"]',
    '[aria-label="Advertisement"]', '[data-testid="unsplash-plus-banner"]',
    'aside a[href^="https://elements.envato.com/"]',
    'header a[href="/plus"]', 'aside a[href^="/plus/"]',
    'footer', '[role="contentinfo"]',
    'header a[href^="/forum/"], nav a[href^="/forum/"]',
    'header a[href^="/upload/"], nav a[href^="/upload/"]',
    'header a[href="/forum"], nav a[href="/forum"]',
    'header a[href="/upload"], nav a[href="/upload"]',
    'header button[aria-label="Upload"], nav button[aria-label="Upload"]'
  ];
  const add = () => {
    const style = document.createElement('style');
    style.textContent = selectors.join(',') + '{display:none!important}';
    document.head?.append(style);
  };
  if (document.head) add();
  else document.addEventListener('DOMContentLoaded', add, { once: true });
})()"#;

pub(super) fn allowed_page(config: &PortalConfig, raw: &str) -> Option<Url> {
    url_policy::page(config, raw)
}

pub(in crate::portal) fn read_text(
    getter: impl FnOnce(&mut PWSTR) -> windows::core::Result<()>,
) -> windows::core::Result<String> {
    let mut raw = PWSTR::null();
    let result = getter(&mut raw);
    let decoded = take_pwstr(raw);
    result.map(|()| decoded)
}

pub(super) fn install(
    view: &ICoreWebView2,
    env: ICoreWebView2Environment,
    config: std::sync::Arc<PortalConfig>,
    hooks: &mut Hooks,
) -> Result<(), PortalDiagnostic> {
    let resource_error = |error| hresult("resource_filter", error);
    // The legacy filter does not provide equivalent coverage for iframes and workers.
    // Fail before navigating unless the Runtime supports filtering all request sources.
    let newer: ICoreWebView2_22 = view.cast().map_err(resource_error)?;
    let response = unsafe {
        env.CreateWebResourceResponse(
            None::<&IStream>,
            204,
            w!("No Content"),
            w!("Cache-Control: no-store\r\n"),
        )
        .map_err(resource_error)?
    };
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| unsafe {
        if let Some(args) = args {
            let uri = args
                .Request()
                .and_then(|request| read_text(|raw| request.Uri(raw)));
            if let Some(fixture) = &config.phase4_fixture {
                // Install denial FIRST: a malformed request or COM/stream error must not fall through.
                args.SetResponse(&response)?;
                let request = args.Request()?;
                if read_text(|raw| request.Method(raw))? == "GET" {
                    let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                    args.ResourceContext(&mut context)?;
                    if let Some((mime, bytes)) = fixture.response(&uri?, context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT) {
                        let raw = windows_sys::Win32::UI::Shell::SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
                        if !raw.is_null() {
                            let stream = IStream::from_raw(raw);
                            let headers = windows::core::HSTRING::from(format!("Content-Type: {mime}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; img-src https://i.pinimg.com; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n"));
                            let local = env.CreateWebResourceResponse(&stream, 200, w!("OK"), &headers)?;
                            args.SetResponse(&local)?;
                        }
                    }
                }
            } else if !uri.is_ok_and(|uri| url_policy::resource(&config, &uri)) {
                args.SetResponse(&response)?;
            }
        }
        Ok(())
    }));
    unsafe {
        event!(
            hooks,
            view,
            add_WebResourceRequested,
            remove_WebResourceRequested,
            handler
        );
        newer
            .AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )
            .map_err(resource_error)?;
        hooks.push(move || {
            if let Err(error) = newer.RemoveWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            ) {
                warning(&resource_error(error));
            }
        });
    }
    Ok(())
}
