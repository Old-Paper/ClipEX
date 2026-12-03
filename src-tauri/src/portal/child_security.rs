// 职责：安装首航前的隔离策略，持有并撤除业务事件订阅。
// 输入：Tauri 提供的现有 controller、环境和标签上下文。
// 输出：可反向解绑的订阅与受控下载状态。
use super::*;
use crate::portal::{sniffer, Portal};

pub(super) type DropHook = Box<dyn FnOnce()>;
#[derive(Default)]
pub(super) struct Hooks(Vec<DropHook>);
impl Hooks {
    pub(super) fn push(&mut self, hook: impl FnOnce() + 'static) {
        self.0.push(Box::new(hook));
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in self.0.drain(..).rev() {
            hook();
        }
    }
}

macro_rules! event {
    ($hooks:expr, $view:expr, $add:ident, $remove:ident, $handler:expr) => {{
        let mut token = 0;
        $view
            .$add(&$handler, &mut token)
            .map_err(|error| hresult(stringify!($add), error))?;
        let handle = $view.clone();
        $hooks.push(move || {
            if let Err(error) = handle.$remove(token) {
                warning(&hresult(stringify!($remove), error));
            }
        });
    }};
}
pub(super) use event;

pub(super) unsafe fn configure(
    controller: &ICoreWebView2Controller,
    view: &ICoreWebView2,
    environment: ICoreWebView2Environment,
    ctx: &Context,
    host: &tauri::Window,
    keys: Arc<sniffer::receipt::Keys>,
    downloads: Downloads,
    navigation: DownloadNavigation,
) -> Result<(Hooks, std::rc::Rc<sniffer::native::Registration>), PortalDiagnostic> {
    let mut hooks = Hooks::default();
    let drop: ICoreWebView2Controller4 = controller
        .cast()
        .map_err(|e| hresult("drop_interface", e))?;
    drop.SetAllowExternalDrop(false)
        .map_err(|e| hresult("disable_external_drop", e))?;
    webview_settings::configure_settings(view, ctx.config.smoke_cdp_port.is_some())?;
    let profile_view: ICoreWebView2_13 = view
        .cast()
        .map_err(|e| hresult("profile_view_interface", e))?;
    let profile = profile_view
        .Profile()
        .map_err(|e| hresult("profile_view", e))?;
    let fallback = ctx
        .app
        .state::<Portal>()
        .download_quarantine()
        .map_err(|e| {
            issue(
                "download_quarantine",
                &e.code,
                "无法准备隔离的下载暂存目录。",
            )
        })?;
    profile
        .SetDefaultDownloadFolderPath(PCWSTR(wide(&fallback).as_ptr()))
        .map_err(|e| hresult("download_folder", e))?;
    webview_filter::install(view, environment, ctx.config.clone(), &mut hooks)?;
    webview_hooks::install(view, ctx.clone(), navigation.clone(), &mut hooks)?;
    webview_popup_policy::install(view, ctx.clone(), &mut hooks)?;
    let hwnd = host
        .hwnd()
        .map_err(|e| webview_host::diagnostic("host_handle", e))?;
    let bridge = std::rc::Rc::new(sniffer::native::install(
        view,
        ctx.clone(),
        keys,
        hwnd.0.cast(),
    )?);
    let detach = bridge.clone();
    let target = view.clone();
    hooks.push(move || detach.detach(&target));
    webview_download::install(view, ctx.clone(), downloads, navigation, &mut hooks)?;
    Ok((hooks, bridge))
}
