// 职责：配置隔离原生 WebView2 控制器，并执行主线程浏览器操作。
// 输入：专属环境配置、宿主视口与已经验证的数据目录。
// 输出：无 Tauri IPC 的原生浏览器及各操作的 HRESULT 诊断。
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
#[path = "webview_settings.rs"]
mod webview_settings;

use std::{cell::Cell, os::windows::ffi::OsStrExt, path::Path, sync::Arc};

use tauri::{AppHandle, Manager};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::{
    core::{Interface, PCWSTR},
    Win32::Foundation::RECT,
};

use crate::{
    models::{PortalDiagnostic, PortalNavigation},
    portal::{
        config::PortalConfig,
        diagnostics::{hresult, issue, warning},
    },
};
pub(super) use webview_boot::{cancel_startup, create};
use webview_download::Downloads;
pub(super) use webview_filter::read_text as read_source;
use webview_download_navigation::DownloadNavigation;
use webview_host::Host;

#[derive(Clone)]
pub(super) struct Context {
    pub app: AppHandle,
    pub config: Arc<PortalConfig>,
    pub generation: u64,
}

pub(super) struct Native {
    controller: ICoreWebView2Controller,
    sniffer_token: String,
    view: ICoreWebView2,
    audio: Option<ICoreWebView2_8>,
    downloads: Downloads,
    closed: Cell<bool>,
    navigation: DownloadNavigation,
    host: Host,
}

pub(super) fn navigation_url(config: &PortalConfig, raw: &str) -> Option<url::Url> {
    webview_filter::allowed_page(config, raw)
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn close_controller(controller: &ICoreWebView2Controller) {
    if let Err(error) = unsafe { controller.Close() } {
        warning(&hresult("controller_close", error));
    }
}

impl Native {
    unsafe fn attach(
        controller: ICoreWebView2Controller,
        environment: ICoreWebView2Environment,
        ctx: &Context,
        host: Host,
    ) -> Result<Self, PortalDiagnostic> {
        let sniffer_token = uuid::Uuid::new_v4().to_string();
        let result = Self::configure(&controller, environment, ctx, &sniffer_token);
        match result {
            Ok((view, audio, downloads, navigation)) => Ok(Self {
                controller,
                sniffer_token,
                view,
                audio,
                downloads,
                closed: Cell::new(false),
                navigation,
                host,
            }),
            Err(diagnostic) => {
                close_controller(&controller);
                Err(diagnostic)
            }
        }
    }

    unsafe fn configure(
        controller: &ICoreWebView2Controller,
        environment: ICoreWebView2Environment,
        ctx: &Context,
        sniffer_token: &str,
    ) -> Result<
        (
            ICoreWebView2,
            Option<ICoreWebView2_8>,
            Downloads,
            DownloadNavigation,
        ),
        PortalDiagnostic,
    > {
        controller
            .SetIsVisible(false)
            .map_err(|error| hresult("set_visible", error))?;
        let view = controller
            .CoreWebView2()
            .map_err(|error| hresult("attach_view", error))?;
        let audio = match view.cast::<ICoreWebView2_8>() {
            Ok(audio) => {
                if let Err(error) = audio.SetIsMuted(true) {
                    warning(&hresult("set_muted", error));
                }
                Some(audio)
            }
            Err(error) => {
                warning(&hresult("audio_interface", error));
                None
            }
        };
        let drop: ICoreWebView2Controller4 = controller
            .cast()
            .map_err(|error| hresult("drop_interface", error))?;
        drop.SetAllowExternalDrop(false)
            .map_err(|error| hresult("disable_external_drop", error))?;
        webview_settings::configure_settings(&view, ctx.config.smoke_cdp_port.is_some())?;
        let profile_view: ICoreWebView2_13 = view
            .cast()
            .map_err(|error| hresult("profile_view_interface", error))?;
        let profile = profile_view
            .Profile()
            .map_err(|error| hresult("profile_view", error))?;
        // No user Known Folder as a fallback, including the browser's suggested path.
        let fallback = ctx
            .app
            .state::<crate::portal::Portal>()
            .download_quarantine()
            .map_err(|error| {
                issue(
                    "download_quarantine",
                    &error.code,
                    "无法准备隔离的下载暂存目录。",
                )
            })?;
        profile
            .SetDefaultDownloadFolderPath(PCWSTR(wide(&fallback).as_ptr()))
            .map_err(|error| hresult("download_folder", error))?;
        webview_filter::install(&view, environment, ctx.config.clone())
            .map_err(|error| hresult("resource_filter", error))?;
        let navigation = DownloadNavigation::default();
        webview_hooks::install(&view, ctx.clone(), navigation.clone())?;
        super::sniffer::native::install(&view, ctx.clone(), sniffer_token.into())?;
        let downloads = Downloads::default();
        webview_download::install(&view, ctx.clone(), downloads.clone(), navigation.clone())
            .map_err(|error| hresult("download_handler", error))?;
        Ok((view, audio, downloads, navigation))
    }

    pub(super) fn sniffer_feedback(&self, id: &str, state: &str, message: &str) {
        super::sniffer::native::feedback(&self.view, id, state, message);
    }

    pub(super) fn consume_download(&self, id: u64) -> bool {
        self.navigation.finish(id)
    }

    pub(super) fn navigate(&self, url: &str) -> Result<(), PortalDiagnostic> {
        let url: Vec<u16> = url.encode_utf16().chain([0]).collect();
        unsafe { self.view.Navigate(PCWSTR(url.as_ptr())) }
            .map_err(|error| hresult("navigate", error))
    }

    pub(super) fn action(&self, action: PortalNavigation) -> Result<(), PortalDiagnostic> {
        unsafe {
            let mut can = false.into();
            match action {
                PortalNavigation::Back => {
                    self.view
                        .CanGoBack(&mut can)
                        .map_err(|error| hresult("can_go_back", error))?;
                    if can.as_bool() {
                        self.view
                            .GoBack()
                            .map_err(|error| hresult("go_back", error))?;
                    }
                }
                PortalNavigation::Forward => {
                    self.view
                        .CanGoForward(&mut can)
                        .map_err(|error| hresult("can_go_forward", error))?;
                    if can.as_bool() {
                        self.view
                            .GoForward()
                            .map_err(|error| hresult("go_forward", error))?;
                    }
                }
                PortalNavigation::Reload => self
                    .view
                    .Reload()
                    .map_err(|error| hresult("reload", error))?,
            }
        }
        Ok(())
    }

    pub(super) fn visibility(&self, show: bool) -> Result<(), PortalDiagnostic> {
        if !show {
            self.host.visibility(false)?;
        }
        if let Some(audio) = &self.audio {
            if let Err(error) = unsafe { audio.SetIsMuted(!show) } {
                warning(&hresult("set_muted", error));
            }
        }
        unsafe { self.controller.SetIsVisible(show) }
            .map_err(|error| hresult("set_visible", error))?;
        if show {
            self.host.visibility(true)?;
        }
        Ok(())
    }

    pub(super) fn layout(&self, bounds: RECT) -> Result<(), PortalDiagnostic> {
        self.host.layout(bounds)?;
        let local = RECT {
            right: bounds.right - bounds.left,
            bottom: bounds.bottom - bounds.top,
            ..Default::default()
        };
        unsafe { self.controller.SetBounds(local) }
            .map_err(|error| hresult("set_bounds", error))?;
        self.parent_moved();
        Ok(())
    }

    pub(super) fn parent_moved(&self) {
        if let Err(error) = unsafe { self.controller.NotifyParentWindowPositionChanged() } {
            warning(&hresult("host_position_changed", error));
        }
    }

    pub(super) fn has_pending_downloads(&self) -> bool {
        self.downloads.has_pending()
    }

    pub(super) fn shutdown(&self, app: &AppHandle) {
        if self.closed.replace(true) {
            return;
        }
        if let Err(diagnostic) = self.visibility(false) {
            warning(&diagnostic);
        }
        self.downloads.abort_all(app);
        if let Err(error) = unsafe { self.view.Stop() } {
            warning(&hresult("stop", error));
        }
        close_controller(&self.controller);
        self.host.close();
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        if !self.closed.get() {
            close_controller(&self.controller);
        }
    }
}
