// 职责：管理 Tauri child 拥有的原生视图和短期 COM 服务引用。
// 输入：主线程已挂载的 child、controller 及所属标签代次。
// 输出：布局、导航、消息与按所有权顺序解绑释放。
#[path = "child_builder.rs"]
mod child_builder;
#[path = "child_security.rs"]
mod child_security;
#[path = "webview_boot.rs"]
mod webview_boot;
#[path = "webview_download.rs"]
mod webview_download;
#[path = "webview_download_navigation.rs"]
mod webview_download_navigation;
#[path = "webview_filter.rs"]
mod webview_filter;
#[path = "webview_hooks.rs"]
mod webview_hooks;
#[path = "webview_host.rs"]
mod webview_host;
#[path = "webview_pixabay.rs"]
pub(super) mod webview_pixabay;
#[path = "webview_popup_policy.rs"]
mod webview_popup_policy;
#[path = "webview_settings.rs"]
mod webview_settings;

use crate::{
    models::{PortalDiagnostic, PortalNavigation},
    portal::{
        config::PortalConfig,
        diagnostics::{hresult, issue, warning},
        lifecycle, sniffer,
    },
};
use std::{cell::RefCell, os::windows::ffi::OsStrExt, path::Path, rc::Rc, sync::Arc};
use tauri::{webview::PlatformWebview, AppHandle, Manager, Webview, Window};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, Microsoft::Web::WebView2::Win32::*,
};
pub(super) use webview_boot::create;
use webview_download::Downloads;
use webview_download_navigation::DownloadNavigation;
pub(super) use webview_filter::read_text as read_source;
use windows::core::{Interface, PCWSTR};

#[derive(Clone)]
pub(in crate::portal) struct Context {
    pub app: AppHandle,
    pub config: Arc<PortalConfig>,
    pub workspace_epoch: String,
    pub tab_id: String,
    pub generation: u64,
}

pub(super) struct Native {
    child: Webview,
    host: Window,
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
    audio: ICoreWebView2_8,
    downloads: Downloads,
    navigation: DownloadNavigation,
    bridge: Rc<sniffer::native::Registration>,
    hooks: RefCell<Option<child_security::Hooks>>,
}

pub(super) fn navigation_url(config: &PortalConfig, raw: &str) -> Option<url::Url> {
    webview_filter::allowed_page(config, raw)
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

impl Native {
    fn attach(
        child: Webview,
        host: Window,
        platform: PlatformWebview,
        ctx: &Context,
        keys: Arc<sniffer::receipt::Keys>,
    ) -> Result<Self, PortalDiagnostic> {
        let controller = platform.controller();
        let (view, audio, hooks, bridge, downloads, navigation) = unsafe {
            controller
                .SetIsVisible(false)
                .map_err(|e| hresult("set_visible", e))?;
            let view = controller
                .CoreWebView2()
                .map_err(|e| hresult("attach_view", e))?;
            crate::portal::url_policy::verify_browser_route(&ctx.config, ctx.generation, &view)?;
            let audio: ICoreWebView2_8 = view.cast().map_err(|e| hresult("audio_interface", e))?;
            audio
                .SetIsMuted(true)
                .map_err(|e| hresult("set_muted", e))?;
            let downloads = Downloads::default();
            let navigation = DownloadNavigation::default();
            let (hooks, bridge) = child_security::configure(
                &controller,
                &view,
                platform.environment(),
                ctx,
                &host,
                keys,
                downloads.clone(),
                navigation.clone(),
            )?;
            (view, audio, hooks, bridge, downloads, navigation)
        };
        Ok(Self {
            child,
            host,
            controller,
            view,
            audio,
            downloads,
            navigation,
            bridge,
            hooks: RefCell::new(Some(hooks)),
        })
    }

    pub(super) fn verify_boot(&self, ctx: &Context) -> Result<(), PortalDiagnostic> {
        // The initial empty document can predate document-created scripts. Do not poll it.
        // This callback confirms registration on this controller before its first HTTP(S) page.
        let identity = ctx.clone();
        let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
            move |result, id| {
                match result {
                    Ok(()) if !id.is_empty() => {
                        lifecycle::defer(&identity, lifecycle::boot_verified)
                    }
                    Ok(()) => lifecycle::browser_failed(
                        &identity,
                        issue(
                            "boot_script_register",
                            "missing_script_id",
                            "WebView2 未确认初始化脚本注册。",
                        ),
                    ),
                    Err(error) => {
                        lifecycle::browser_failed(&identity, hresult("boot_script_register", error))
                    }
                }
                Ok(())
            },
        ));
        // Wry has already awaited the builder scripts; this no-op is an asynchronous fence.
        unsafe {
            self.view
                .AddScriptToExecuteOnDocumentCreated(windows::core::w!("void 0"), &done)
        }
        .map_err(|e| hresult("boot_script_register", e))
    }
    pub(super) fn revoke_input(&self) {
        self.bridge.revoke_input();
    }

    pub(super) fn post(&self, value: &serde_json::Value) {
        self.bridge.post(&self.view, value);
    }

    pub(super) fn consume_download(&self, id: u64) -> bool {
        self.navigation.finish(id)
    }

    pub(super) fn navigate(&self, url: &str) -> Result<(), PortalDiagnostic> {
        let raw: Vec<u16> = url.encode_utf16().chain([0]).collect();
        unsafe { self.view.Navigate(PCWSTR(raw.as_ptr())) }.map_err(|e| hresult("navigate", e))
    }

    pub(super) fn action(&self, action: PortalNavigation) -> Result<(), PortalDiagnostic> {
        let mut can = false.into();
        unsafe {
            match action {
                PortalNavigation::Back => self.view.CanGoBack(&mut can).and_then(|()| {
                    if can.as_bool() {
                        self.view.GoBack()
                    } else {
                        Ok(())
                    }
                }),
                PortalNavigation::Forward => self.view.CanGoForward(&mut can).and_then(|()| {
                    if can.as_bool() {
                        self.view.GoForward()
                    } else {
                        Ok(())
                    }
                }),
                PortalNavigation::Reload => self.view.Reload(),
            }
        }
        .map_err(|e| hresult("navigate_history", e))
    }

    pub(super) fn shutdown(&self, ctx: &Context) {
        let Some(hooks) = self.hooks.borrow_mut().take() else {
            return;
        };
        if let Err(error) = self.visibility(false) {
            warning(&error);
        }
        self.downloads.abort_all(&ctx.app);
        webview_pixabay::detach(ctx.generation);
        if let Err(e) = unsafe { self.view.Stop() } {
            warning(&hresult("stop", e));
        }
        drop(hooks);
        if let Err(e) = self.child.close() {
            warning(&webview_host::diagnostic("child_close", e));
        }
        webview_host::destroy(&self.host);
    }
}
