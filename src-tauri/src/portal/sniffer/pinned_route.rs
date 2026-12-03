// 职责：每跳限制下载目的地，拒绝无法钉住目标的代理并验证整批解析结果。
// 输入：已解析 URL、特定站点的路由范围和当前系统解析结果。
// 输出：供请求客户端固定连接的已验证地址，不改变 URL 的 Host/SNI。
use std::net::SocketAddr;
use std::time::Duration;

use reqwest::ClientBuilder;
use url::{Host, Url};

use crate::{models::IpcError, network_proxy::ResolvedProxy};

use super::{blocked, error, timeout, url_policy::public_ip, Net};
use crate::portal::sniffer::quick_policy::{myinstants_mp3, pinterest_cdn};

#[cfg(test)]
#[path = "pinned_route_tests.rs"]
mod tests;

#[derive(Clone, Copy, Default)]
pub(in crate::portal::sniffer) enum Scope {
    #[default]
    Public,
    MyInstants,
    Pinterest,
}

pub(in crate::portal::sniffer) fn verified_proxy(proxy: &ResolvedProxy) -> Result<(), IpcError> {
    if proxy.https().is_some() {
        // The configured proxy transports resolve the CONNECT hostname themselves, or
        // give no reliable proof of the ultimate public destination. Never hand them the URL.
        return Err(error(
            "sniffer_proxy",
            "无法验证 MyInstants 代理的最终目标。请将素材网代理设为直连后重试。",
        ));
    }
    Ok(())
}

fn public_domain(domain: &str) -> bool {
    let domain = domain.trim_end_matches('.');
    domain.contains('.')
        && domain != "home.arpa"
        && ![
            ".localhost",
            ".local",
            ".internal",
            ".home.arpa",
            ".test",
            ".invalid",
        ]
        .iter()
        .any(|suffix| domain.ends_with(suffix))
}

pub(super) fn check_scope(scope: Scope, page: Option<&Url>, url: &Url) -> Result<(), IpcError> {
    let allowed = match scope {
        Scope::Public => true,
        Scope::MyInstants => page.is_some_and(|page| myinstants_mp3(page, url)),
        Scope::Pinterest => pinterest_cdn(url),
    };
    if allowed {
        Ok(())
    } else {
        Err(blocked())
    }
}

fn pin_set(
    addresses: impl IntoIterator<Item = SocketAddr>,
    port: u16,
) -> Result<Vec<SocketAddr>, IpcError> {
    let mut pinned = Vec::new();
    for address in addresses {
        if !public_ip(address.ip()) || address.port() != port || pinned.len() >= 64 {
            return Err(blocked());
        }
        pinned.push(address);
    }
    if pinned.is_empty() {
        return Err(error("sniffer_network", "素材服务器没有可用地址"));
    }
    Ok(pinned)
}

pub(super) async fn pin(
    net: &Net<'_>,
    builder: ClientBuilder,
    url: &Url,
    scope: Scope,
    page: Option<&Url>,
) -> Result<ClientBuilder, IpcError> {
    let port = url.port_or_known_default().ok_or_else(blocked)?;
    check_scope(scope, page, url)?;
    let host = url.host().ok_or_else(blocked)?;
    #[cfg(test)]
    if let Some(addr) = net
        .fixture
        .filter(|addr| addr.port() == port && addr.ip().is_loopback())
    {
        if host == Host::Domain("fixture.test") && url.scheme() == "http" {
            return Ok(builder.resolve_to_addrs("fixture.test", &[addr]));
        }
    }
    if url.port().is_some() {
        // Explicit default ports are removed by url::Url; other public ports are not media egress.
        return Err(blocked());
    }
    match host {
        Host::Domain(domain) if public_domain(domain) => {
            let resolved = net
                .wait(tokio::time::timeout(
                    Duration::from_secs(6),
                    tokio::net::lookup_host((domain, port)),
                ))
                .await?
                .map_err(|_| timeout())?
                .map_err(|_| error("sniffer_network", "无法解析素材服务器"))?;
            // A new direct-only client per hop pins the entire validated set. Do not
            // hand the hostname to a proxy or reuse a client pool across redirects.
            Ok(builder.resolve_to_addrs(domain, &pin_set(resolved, port)?))
        }
        Host::Ipv4(ip) if public_ip(ip.into()) => Ok(builder),
        Host::Ipv6(ip) if public_ip(ip.into()) => Ok(builder),
        _ => Err(blocked()),
    }
}
