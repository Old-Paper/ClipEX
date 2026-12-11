// 职责：将启动快照转换成无直连回退的 WebView2 路由，保留独立的验收路由。
// 输入：全局代理解析结果、隔离配置，以及可能覆盖浏览器参数的环境变量。
// 输出：供启动与核验共用的开关；生产直连必须另行取得受限公网网关。
use crate::{models::PortalDiagnostic, network_proxy::{ProxyError, ResolvedProxy}};

use super::{config::PortalConfig, diagnostics::issue};

const NO_UDP: &str = "--force-webrtc-ip-handling-policy=disable_non_proxied_udp";
const NO_BYPASS: &str = "--proxy-bypass-list=<-loopback>";
const BLOCKED: &str = "clipex-denied.invalid";
const OVERRIDES: &[&str] = &[
    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
    "WEBVIEW2_ENVIRONMENT_PARAMS",
    "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
    "WEBVIEW2_USE_EDGE_VIEW",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Switches(Vec<String>);

impl Switches {
    fn new(route: Vec<String>) -> Self {
        let mut args = route;
        args.extend([NO_UDP.to_owned(), "--disable-quic".to_owned()]);
        Self(args)
    }

    // Endpoints are canonicalized and restricted below; only our own resolver rule has spaces.
    pub(super) fn command_line(&self) -> String {
        self.0.iter().map(|arg| {
            if arg.contains(' ') { format!("\"{arg}\"") } else { arg.clone() }
        }).collect::<Vec<_>>().join(" ")
    }

    pub(super) fn expected(&self) -> Vec<&str> {
        self.0.iter().map(String::as_str).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Route {
    PinnedDirect,
    Explicit(Switches),
}

pub(super) fn select(config: &PortalConfig) -> Result<Route, PortalDiagnostic> {
    if OVERRIDES.iter().any(|key| std::env::var_os(key).is_some()) {
        return Err(issue(
            "proxy_config", "webview_override",
            "WebView2 启动环境可能覆盖素材网代理。请清除浏览器启动覆盖后重试。",
        ));
    }
    if config.isolated {
        return Ok(Route::Explicit(isolated_route(
            config.mock.as_ref().and_then(url::Url::port), config.smoke_proxy_port,
        )));
    }
    let resolved = config.resolve_proxy();
    configured_route(resolved.as_ref())
}

pub(super) fn loopback_proxy_port(config: &PortalConfig) -> Option<u16> {
    if config.isolated {
        return config.smoke_proxy_port;
    }
    let resolved = config.resolve_proxy().ok()?;
    let url = url::Url::parse(resolved.https()?).ok()?;
    let is_loopback = match url.host()? {
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
        url::Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
    };
    if !is_loopback {
        return None;
    }
    url.port().or(match url.scheme() {
        "http" => Some(80),
        "https" => Some(443),
        "socks5" | "socks5h" => Some(1080),
        _ => None,
    })
}

fn configured_route(proxy: Result<&ResolvedProxy, &ProxyError>) -> Result<Route, PortalDiagnostic> {
    let proxy = proxy.map_err(|error| match error {
        ProxyError::AutomaticProxy => issue(
            "proxy_config", "automatic_proxy_unsupported",
            "素材网不支持 Windows 自动代理脚本或自动检测。请选择手动代理或直连并重启 ClipEX。",
        ),
        _ => invalid_proxy(),
    })?;
    match (proxy.http(), proxy.https()) {
        (None, None) => Ok(Route::PinnedDirect),
        (Some(_), Some(https)) => {
            // Only HTTPS:443 is admitted by the native navigation/resource filters. The
            // trusted proxy resolves public site names; it must enforce private-IP denial.
            // Chromium uses the non-empty 'other' list (socks=) first for WS/WSS. Do not
            // offer those or plaintext HTTP an upstream, even if a renderer omits a hook.
            let https = chromium_endpoint(https)?;
            let deny = format!("http://{BLOCKED}:1");
            Ok(Route::Explicit(Switches::new(vec![
                format!("--proxy-server=http={deny};https={https};socks={deny}"),
                NO_BYPASS.to_owned(),
                format!("--host-resolver-rules=MAP {BLOCKED} ~NOTFOUND"),
                "--dns-prefetch-disable".to_owned(),
            ])))
        }
        _ => Err(invalid_proxy()),
    }
}

pub(super) fn pinned_direct(port: u16) -> Switches {
    // This loopback gateway is the sole route; --no-proxy-server would disable it,
    // bypassing full DNS-answer validation and fixed SocketAddr dialing.
    Switches::new(vec![
        format!("--proxy-server=http://127.0.0.1:{port}"), NO_BYPASS.to_owned(),
        // Chromium applies resolver rules to the explicit proxy itself, even to a numeric host.
        // Exclude only the gateway address from DNS denial. This is not a proxy bypass rule.
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".to_owned(),
        "--dns-prefetch-disable".to_owned(),
    ])
}

fn isolated_route(mock_port: Option<u16>, smoke_proxy_port: Option<u16>) -> Switches {
    let (server, bypass) = if let Some(port) = smoke_proxy_port {
        let endpoint = format!("http://127.0.0.1:{port}");
        (format!("http={endpoint};https={endpoint};socks={endpoint}"), NO_BYPASS.to_owned())
    } else {
        let bypass = mock_port.map_or_else(|| NO_BYPASS.to_owned(), |p| format!("{NO_BYPASS};http://127.0.0.1:{p}"));
        ("http://127.0.0.1:1".to_owned(), bypass)
    };
    Switches::new(vec![format!("--proxy-server={server}"), bypass])
}

fn chromium_endpoint(raw: &str) -> Result<String, PortalDiagnostic> {
    let (scheme, endpoint) = raw.split_once("://").ok_or_else(invalid_proxy)?;
    // Even a canonicalized URL must not introduce a new Chromium rule, list or switch.
    if endpoint.is_empty() || !endpoint.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b':' | b'[' | b']')
    }) {
        return Err(invalid_proxy());
    }
    let scheme = match scheme {
        "http" | "https" | "socks5" => scheme,
        "socks5h" => "socks5",
        _ => return Err(invalid_proxy()),
    };
    Ok(format!("{scheme}://{endpoint}"))
}

fn invalid_proxy() -> PortalDiagnostic {
    issue("proxy_config", "invalid_proxy", "无法应用全局网络代理。请检查代理设置后完全退出并重启 ClipEX。")
}

#[cfg(test)]
#[path = "webview_proxy_tests.rs"]
mod tests;
