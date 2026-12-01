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

use crate::portal::{config::PortalConfig, url_policy};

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
) -> windows::core::Result<()> {
    // The legacy filter does not provide equivalent coverage for iframes and workers.
    // Fail before navigating unless the Runtime supports filtering all request sources.
    let newer: ICoreWebView2_22 = view.cast()?;
    let response = unsafe {
        env.CreateWebResourceResponse(
            None::<&IStream>,
            204,
            w!("No Content"),
            w!("Cache-Control: no-store\r\n"),
        )?
    };
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| unsafe {
        if let Some(args) = args {
            let uri = args
                .Request()
                .and_then(|request| read_text(|raw| request.Uri(raw)));
            if !uri.is_ok_and(|uri| url_policy::resource(&config, &uri)) {
                args.SetResponse(&response)?;
            }
        }
        Ok(())
    }));
    unsafe {
        view.add_WebResourceRequested(&handler, &mut 0)?;
        newer.AddWebResourceRequestedFilterWithRequestSourceKinds(
            w!("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        )?;
    }
    Ok(())
}
