// 职责：按启动路由选用受信代理，或按存活控制器代次管理直连的受限 HTTPS 隧道。
// 输入：隔离配置、启动时代理快照、创建/关闭代次与实际浏览器进程参数。
// 输出：WebView2 唯一显式路由，或首航前的脱敏拒绝诊断。
use std::{collections::BTreeSet, net::TcpListener, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};
use tokio::sync::oneshot;
use crate::{models::PortalDiagnostic, portal::{config::PortalConfig, diagnostics::issue, webview_proxy}};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

#[path = "browser_tunnel.rs"]
mod tunnel;
#[path = "browser_route_verify.rs"]
mod verify;
#[cfg(test)]
#[path = "browser_egress_tests.rs"]
mod tests;

struct Gateway {
    leases: BTreeSet<u64>,
    port: u16,
    verified: Arc<AtomicBool>,
    _stop: oneshot::Sender<()>,
}

static GATEWAY: Mutex<Option<Gateway>> = Mutex::new(None);

fn unavailable() -> PortalDiagnostic {
    issue("browser_egress", "gateway_unavailable", "无法建立受限的本机浏览器出口。网页未打开。")
}

fn new_gateway() -> Result<Gateway, PortalDiagnostic> {
    let fail = |_| unavailable();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(fail)?;
    listener.set_nonblocking(true).map_err(fail)?;
    let port = listener.local_addr().map_err(fail)?.port();
    let (stop, stopped) = oneshot::channel();
    let verified = Arc::new(AtomicBool::new(false));
    let gate = verified.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(socket) = tokio::net::TcpListener::from_std(listener) {
            tunnel::serve(socket, stopped, gate).await;
        }
    });
    Ok(Gateway { leases: BTreeSet::new(), verified, port, _stop: stop })
}

pub(in crate::portal) fn browser_arguments(config: &PortalConfig, generation: u64) -> Result<String, PortalDiagnostic> {
    verify::no_managed_route()?;
    if let webview_proxy::Route::Explicit(args) = webview_proxy::select(config)? {
        return Ok(args.command_line());
    }
    let mut state = GATEWAY.lock().map_err(|_| unavailable())?;
    if state.is_none() { *state = Some(new_gateway()?); }
    let gateway = state.as_mut().ok_or_else(unavailable)?;
    gateway.leases.insert(generation);
    Ok(webview_proxy::pinned_direct(gateway.port).command_line())
}

pub(in crate::portal) fn release_browser_route(generation: u64) {
    let mut state = GATEWAY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(gateway) = state.as_mut() {
        gateway.leases.remove(&generation);
        if gateway.leases.is_empty() {
            gateway.verified.store(false, Ordering::Release);
            state.take(); // dropping the sender cancels accept and all child tunnels
        }
    }
}

pub(in crate::portal) fn verify_browser_route(config: &PortalConfig, generation: u64, view: &ICoreWebView2) -> Result<(), PortalDiagnostic> {
    verify::no_managed_route()?;
    let args = verify::browser_command(view)?;
    if let webview_proxy::Route::Explicit(expected) = webview_proxy::select(config)? {
        return verify::switches(&args, &expected.expected());
    }
    let state = GATEWAY.lock().map_err(|_| unavailable())?;
    let gateway = state.as_ref().filter(|g| g.leases.contains(&generation)).ok_or_else(unavailable)?;
    verify::switches(&args, &webview_proxy::pinned_direct(gateway.port).expected())?;
    gateway.verified.store(true, Ordering::Release);
    Ok(())
}
