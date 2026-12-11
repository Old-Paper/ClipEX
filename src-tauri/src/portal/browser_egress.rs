// 职责：按活跃会话动态选用受信代理，或复用稳定端口的受限 HTTPS 直连隧道。
// 输入：隔离配置、实时代理读取闭包、创建/关闭代次与实际浏览器进程参数。
// 输出：WebView2 唯一显式路由、旧进程退出同步信号与脱敏的细分导航诊断。
use std::{
    collections::BTreeMap,
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::{oneshot, watch};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use crate::{
    models::PortalDiagnostic,
    portal::{
        config::PortalConfig,
        diagnostics::{issue, navigation},
        webview_proxy,
    },
};

#[path = "browser_tunnel.rs"]
mod tunnel;
#[path = "browser_route_verify.rs"]
mod verify;
pub(in crate::portal) use verify::{process_alive, wait_process_exit, BrowserPid};
#[cfg(test)]
#[path = "browser_egress_tests.rs"]
mod tests;

#[derive(Clone, PartialEq, Eq)]
enum ActiveRoute {
    PinnedDirect(u16),
    Explicit {
        switches: webview_proxy::Switches,
        loopback_port: Option<u16>,
    },
}

impl ActiveRoute {
    fn switches(&self) -> webview_proxy::Switches {
        match self {
            Self::PinnedDirect(port) => webview_proxy::pinned_direct(*port),
            Self::Explicit { switches, .. } => switches.clone(),
        }
    }
}

struct Gateway {
    port: u16,
    verified: Arc<AtomicBool>,
    note: Arc<AtomicU8>,
    reset_seq: u64,
    reset: watch::Sender<u64>,
    _stop: oneshot::Sender<()>,
}

#[derive(Default)]
struct EgressState {
    gateway: Option<Gateway>,
    leases: BTreeMap<u64, ActiveRoute>,
    last_browser: Option<(BrowserPid, Vec<String>)>,
}

static EGRESS: Mutex<EgressState> = Mutex::new(EgressState {
    gateway: None,
    leases: BTreeMap::new(),
    last_browser: None,
});

fn unavailable() -> PortalDiagnostic {
    issue("browser_egress", "gateway_unavailable", "无法建立受限的本机浏览器出口。网页未打开。")
}

fn new_gateway() -> Result<Gateway, PortalDiagnostic> {
    let fail = |_| unavailable();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(fail)?;
    listener.set_nonblocking(true).map_err(fail)?;
    let port = listener.local_addr().map_err(fail)?.port();
    let (stop, stopped) = oneshot::channel();
    let (reset, reset_rx) = watch::channel(0_u64);
    let verified = Arc::new(AtomicBool::new(false));
    let note = Arc::new(AtomicU8::new(0));
    let gate = verified.clone();
    let tunnel_note = note.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(socket) = tokio::net::TcpListener::from_std(listener) {
            tunnel::serve(socket, stopped, reset_rx, gate, tunnel_note).await;
        }
    });
    Ok(Gateway { port, verified, note, reset_seq: 0, reset, _stop: stop })
}

pub(in crate::portal) fn prepare_browser_route(
    config: &PortalConfig,
    generation: u64,
) -> Result<(String, Option<BrowserPid>), PortalDiagnostic> {
    verify::no_managed_route()?;
    let mut state = EGRESS.lock().map_err(|_| unavailable())?;
    if let Some(existing) = state.leases.values().next().cloned() {
        let switches = existing.switches();
        state.leases.insert(generation, existing);
        return Ok((switches.command_line(), None));
    }
    let selected = webview_proxy::select(config)?;
    let active = match selected {
        webview_proxy::Route::PinnedDirect => {
            if state.gateway.is_none() {
                state.gateway = Some(new_gateway()?);
            }
            let gateway = state.gateway.as_ref().ok_or_else(unavailable)?;
            gateway.note.store(0, Ordering::Release);
            ActiveRoute::PinnedDirect(gateway.port)
        }
        webview_proxy::Route::Explicit(switches) => {
            if let Some(gateway) = state.gateway.as_ref() {
                gateway.verified.store(false, Ordering::Release);
            }
            ActiveRoute::Explicit {
                switches,
                loopback_port: webview_proxy::loopback_proxy_port(config),
            }
        }
    };
    let switches = active.switches();
    let expected: Vec<String> = switches.expected().into_iter().map(str::to_owned).collect();
    let wait_pid = state
        .last_browser
        .as_ref()
        .filter(|(_, prev)| prev != &expected)
        .map(|(pid, _)| *pid);
    state.leases.insert(generation, active);
    Ok((switches.command_line(), wait_pid))
}

pub(in crate::portal) fn route_changed(config: &PortalConfig) -> bool {
    let Ok(state) = EGRESS.lock() else { return false };
    let Some(current) = state.leases.values().next() else { return false };
    let Ok(desired) = webview_proxy::select(config) else { return true };
    match (current, desired) {
        (ActiveRoute::PinnedDirect(_), webview_proxy::Route::PinnedDirect) => false,
        (ActiveRoute::Explicit { switches, .. }, webview_proxy::Route::Explicit(want)) => {
            switches != &want
        }
        _ => true,
    }
}

pub(in crate::portal) fn release_browser_route(generation: u64) {
    let mut state = EGRESS.lock().unwrap_or_else(|e| e.into_inner());
    if state.leases.remove(&generation).is_some() {
        let has_direct = state
            .leases
            .values()
            .any(|route| matches!(route, ActiveRoute::PinnedDirect(_)));
        if !has_direct {
            if let Some(gateway) = state.gateway.as_mut() {
                gateway.verified.store(false, Ordering::Release);
                gateway.reset_seq = gateway.reset_seq.wrapping_add(1);
                let _ = gateway.reset.send(gateway.reset_seq);
            }
        }
    }
}

pub(in crate::portal) fn verify_browser_route(
    _config: &PortalConfig,
    generation: u64,
    view: &ICoreWebView2,
) -> Result<(), PortalDiagnostic> {
    verify::no_managed_route()?;
    let (pid, args) = verify::browser_command(view)?;
    let mut state = EGRESS.lock().map_err(|_| unavailable())?;
    let route = state.leases.get(&generation).cloned().ok_or_else(unavailable)?;
    let switches = route.switches();
    let expected = switches.expected();
    verify::switches(&args, &expected)?;
    if let Some(pid) = pid {
        state.last_browser = Some((pid, expected.into_iter().map(str::to_owned).collect()));
    }
    if matches!(route, ActiveRoute::PinnedDirect(_)) {
        let gateway = state.gateway.as_ref().ok_or_else(unavailable)?;
        gateway.verified.store(true, Ordering::Release);
    }
    Ok(())
}

pub(in crate::portal) fn clear_navigation_note() {
    if let Ok(state) = EGRESS.lock() {
        if let Some(gateway) = state.gateway.as_ref() {
            gateway.note.store(0, Ordering::Release);
        }
    }
}

pub(in crate::portal) fn diagnose_navigation(generation: u64, status: i32) -> PortalDiagnostic {
    if status != 0 {
        return navigation(status);
    }
    let (route, note) = {
        let Ok(state) = EGRESS.lock() else { return navigation(0) };
        let route = state.leases.get(&generation).cloned();
        let note = state
            .gateway
            .as_ref()
            .map_or(0, |g| g.note.load(Ordering::Acquire));
        (route, tunnel::TunnelFailure::from_raw(note))
    };
    let code = "WebErrorStatus UNKNOWN (0)";
    match route {
        Some(ActiveRoute::PinnedDirect(_)) => match note {
            tunnel::TunnelFailure::FakeIp => issue(
                "navigation",
                code,
                "检测到系统 DNS 返回虚拟代理地址（TUN / FakeIP），直连安全网关已拦截。请打开「网络代理设置」配置代理端口，或关闭 TUN FakeIP 后重试。",
            ),
            tunnel::TunnelFailure::NonPublic => issue(
                "navigation",
                code,
                "目标域名解析到了非公网地址，已被直连安全网关拦截。请检查 DNS 或网络代理设置。",
            ),
            tunnel::TunnelFailure::DnsFailed => issue(
                "navigation",
                code,
                "直连模式下无法解析该网站域名。请检查系统 DNS，或打开「网络代理设置」配置代理。",
            ),
            tunnel::TunnelFailure::UpstreamTimeout | tunnel::TunnelFailure::UpstreamUnreachable => issue(
                "navigation",
                code,
                "直连无法连接到该素材网站（连接超时或被阻断）。若该站点需经代理访问，请打开「网络代理设置」配置代理后重试。",
            ),
            tunnel::TunnelFailure::Busy => issue(
                "navigation",
                code,
                "素材网并发连接数已达上限，请关闭部分后台标签后重试。",
            ),
            tunnel::TunnelFailure::None => navigation(0),
        },
        Some(ActiveRoute::Explicit { loopback_port: Some(port), .. }) => {
            let alive = [
                SocketAddr::from(([127, 0, 0, 1], port)),
                SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], port)),
            ]
            .into_iter()
            .any(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(30)).is_ok());
            if !alive {
                issue(
                    "navigation",
                    code,
                    "无法连接到本机代理端口，代理软件可能未启动或端口已变更。请启动代理软件，或打开「网络代理设置」修改后重试。",
                )
            } else {
                issue(
                    "navigation",
                    code,
                    "代理服务未能建立到目标网站的连接（隧道被拒绝或节点不可达）。请检查代理节点与分流规则，或打开「网络代理设置」调整。",
                )
            }
        }
        Some(ActiveRoute::Explicit { loopback_port: None, .. }) => issue(
            "navigation",
            code,
            "配置的远程代理未能建立到目标网站的连接。请检查代理服务器状态或打开「网络代理设置」调整。",
        ),
        None => navigation(0),
    }
}
