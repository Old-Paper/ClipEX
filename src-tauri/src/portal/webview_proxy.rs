// 职责：将素材网代理快照转换成没有直连回退的 Chromium 参数。
// 输入：全局代理解析结果或隔离验收配置，以及可能覆盖代理的环境变量。
// 输出：原生 WebView2 启动参数或脱敏诊断；不改变环境或系统策略。
use crate::{models::PortalDiagnostic, network_proxy::ProxyError};

use super::{config::PortalConfig, diagnostics::issue};

const TRANSPORT_FLAGS: &str =
    "--force-webrtc-ip-handling-policy=disable_non_proxied_udp --disable-quic";
const OVERRIDES: &[&str] = &[
    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
    "WEBVIEW2_ENVIRONMENT_PARAMS",
    "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
    "WEBVIEW2_USE_EDGE_VIEW",
];

pub(super) fn arguments(config: &PortalConfig) -> Result<String, PortalDiagnostic> {
    // The loader can append arguments after ours. Refuse known process-level
    // overrides rather than letting a duplicate switch alter the route.
    if OVERRIDES.iter().any(|key| std::env::var_os(key).is_some()) {
        return Err(issue(
            "proxy_config",
            "webview_override",
            "WebView2 启动环境可能覆盖素材网代理。请清除浏览器启动覆盖后重试。",
        ));
    }
    let route = if config.isolated {
        // Normally bypass the dead proxy for the exact fixture origin only.
        // Proxy smoke instead routes that fixture through its loopback mock proxy.
        isolated_route(
            config.mock.as_ref().and_then(url::Url::port),
            config.smoke_proxy_port,
        )
    } else {
        let proxy = config.proxy.as_ref().map_err(|error| match error {
            ProxyError::AutomaticProxy => issue(
                "proxy_config",
                "automatic_proxy_unsupported",
                "素材网不支持 Windows 自动代理脚本或自动检测。请选择手动代理或直连并重启 ClipEX。",
            ),
            _ => invalid_proxy(),
        })?;
        configured_route(proxy.http(), proxy.https())?
    };
    Ok(format!("{route} {TRANSPORT_FLAGS}"))
}

fn isolated_route(mock_port: Option<u16>, smoke_proxy_port: Option<u16>) -> String {
    if let Some(port) = smoke_proxy_port {
        let endpoint = format!("http://127.0.0.1:{port}");
        return proxy_map(&endpoint, &endpoint, "<-loopback>");
    }
    let mut route = "--proxy-server=http://127.0.0.1:1 --proxy-bypass-list=<-loopback>".to_owned();
    if let Some(port) = mock_port {
        route.push_str(&format!(";http://127.0.0.1:{port}"));
    }
    route
}

fn configured_route(http: Option<&str>, https: Option<&str>) -> Result<String, PortalDiagnostic> {
    let (http, https) = match (http, https) {
        (None, None) => return Ok("--no-proxy-server".to_owned()),
        (Some(http), Some(https)) => (chromium_endpoint(http)?, chromium_endpoint(https)?),
        // A missing scheme in Chromium's map risks falling back to direct.
        _ => return Err(invalid_proxy()),
    };
    Ok(proxy_map(
        &http,
        &https,
        "<-loopback>;localhost;127.0.0.1;[::1]",
    ))
}

fn proxy_map(http: &str, https: &str, bypass: &str) -> String {
    // Chromium's `socks=` names the catch-all list, including WebSockets. Explicit
    // URL schemes still select the actual proxy protocol for that list.
    format!("--proxy-server=http={http};https={https};socks={https} --proxy-bypass-list={bypass}")
}

fn chromium_endpoint(raw: &str) -> Result<String, PortalDiagnostic> {
    let (scheme, endpoint) = raw.split_once("://").ok_or_else(invalid_proxy)?;
    // The shared resolver validates URLs; enforce a narrower command-line
    // grammar so Chromium cannot parse a host as a rule, list or switch.
    if endpoint.is_empty()
        || !endpoint.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b':' | b'[' | b']')
        })
    {
        return Err(invalid_proxy());
    }
    let scheme = match scheme {
        "http" | "https" | "socks5" => scheme,
        // Chromium SOCKSv5 always delegates target DNS lookup to the proxy.
        "socks5h" => "socks5",
        _ => return Err(invalid_proxy()),
    };
    Ok(format!("{scheme}://{endpoint}"))
}

fn invalid_proxy() -> PortalDiagnostic {
    issue(
        "proxy_config",
        "invalid_proxy",
        "无法应用全局网络代理。请检查代理设置后完全退出并重启 ClipEX。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_is_explicit_and_split_proxy_covers_other_protocols() {
        assert_eq!(configured_route(None, None).unwrap(), "--no-proxy-server");
        assert_eq!(
            configured_route(Some("http://proxy.test:8080"), Some("socks5h://[::1]:1080")).unwrap(),
            "--proxy-server=http=http://proxy.test:8080;https=socks5://[::1]:1080;socks=socks5://[::1]:1080 \
             --proxy-bypass-list=<-loopback>;localhost;127.0.0.1;[::1]"
        );
        assert_eq!(
            configured_route(Some("https://proxy.test"), None)
                .unwrap_err()
                .code,
            "invalid_proxy"
        );
    }

    #[test]
    fn endpoint_cannot_inject_chromium_proxy_rules_or_switches() {
        for endpoint in [
            "http://proxy.test,direct://",
            "http://proxy.test;https=direct://",
            "http://proxy.test=direct",
            "http://proxy.test --no-proxy-server",
            "http://proxy.test\"",
        ] {
            assert_eq!(
                chromium_endpoint(endpoint).unwrap_err().code,
                "invalid_proxy"
            );
        }
    }

    #[test]
    fn isolated_route_has_only_its_exact_optional_mock_bypass() {
        assert_eq!(
            isolated_route(None, None),
            "--proxy-server=http://127.0.0.1:1 --proxy-bypass-list=<-loopback>"
        );
        assert_eq!(
            isolated_route(Some(8123), None),
            "--proxy-server=http://127.0.0.1:1 --proxy-bypass-list=<-loopback>;http://127.0.0.1:8123"
        );
        assert_eq!(
            isolated_route(Some(8123), Some(8125)),
            "--proxy-server=http=http://127.0.0.1:8125;https=http://127.0.0.1:8125;socks=http://127.0.0.1:8125 \
             --proxy-bypass-list=<-loopback>"
        );
    }
}
