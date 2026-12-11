// 职责：隔离浏览器 URL 策略与持久化的版权 URL 契约。
// 输入：浏览器原始 URI、已验证的隔离 Mock 入口与下载所属页面。
// 输出：通过长度、协议、主机和广告规则的浏览器 URL 或拒绝结果。
use url::{Host, Url};

use super::config::PortalConfig;

const MAX_URL_BYTES: usize = 4096;

fn valid_text(raw: &str) -> bool {
    raw.len() <= MAX_URL_BYTES
        && !raw.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '\\' | '"' | '<' | '>' | '`')
        })
}

pub(super) fn network_url(raw: &str) -> Option<Url> {
    if !valid_text(raw) {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    // The URL parser can silently strip empty user info or normalize an empty authority.
    if authority.is_empty() || authority.ends_with(':') || authority.contains('@') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.host().is_some() && url.username().is_empty() && url.password().is_none())
        .then_some(url)
}

fn public_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.strip_suffix('.').unwrap_or(name);
            name.contains('.') && name.len() <= 253
                && name.split('.').all(|s| !s.is_empty() && s.len() <= 63
                    && !s.starts_with('-') && !s.ends_with('-')
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
                && !matches!(name.rsplit('.').next(), Some("arpa" | "localhost" | "local" | "internal" | "lan" | "home" | "corp" | "test" | "invalid" | "onion" | "alt" | "example"))
        }
        Some(Host::Ipv4(ip)) => public_ip(ip.into()),
        Some(Host::Ipv6(ip)) => public_ip(ip.into()),
        None => false,
    }
}

pub(in crate::portal) fn public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private() || ip.is_loopback() || ip.is_documentation() || ip.is_link_local()
                || matches!((a,b,c), (0 | 224..=255, _, _) | (100,64..=127,_)
                    | (192,0,0) | (192,88,99) | (198,18 | 19,_)
                    | (192,31,196) | (192,52,193) | (192,175,48)))
        }
        std::net::IpAddr::V6(ip) => {
            let [a, b, c, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!((a,b,c), (0x2001,0..=0x01ff | 0x0db8,_) | (0x2002 | 0x3fff,_,_) | (0x2620,0x004f,0x8000))
        }
    }
}

fn is_tracker(url: &Url) -> bool {
    const TRACKERS: &[&str] = &[
        "doubleclick.net",
        "googlesyndication.com",
        "googleadservices.com",
        "google-analytics.com",
        "googletagmanager.com",
        "adservice.google.com",
        "scorecardresearch.com",
        "hotjar.com",
        "hotjar.io",
        "facebook.net",
        "segment.io",
        "adnxs.com",
        "taboola.com",
        "outbrain.com",
        "carbonads.net",
        "istockphoto.com",
        "shutterstock.com",
        "gettyimages.com",
    ];
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    TRACKERS.iter().any(|domain| {
        host == *domain
            || host
                .strip_suffix(domain)
                .is_some_and(|base| base.ends_with('.'))
    }) || url.path() == "/__clipex_portal_mock_ad"
}

pub(super) fn public_https(raw: &str) -> Option<Url> {
    let url = network_url(raw)?;
    (url.scheme() == "https" && url.port().is_none() && public_host(&url) && !is_tracker(&url))
        .then_some(url)
}

pub(super) fn page(config: &PortalConfig, raw: &str) -> Option<Url> {
    if !config.isolated {
        return public_https(raw);
    }
    if config.phase4_fixture.is_some() {
        return matches!(raw, super::phase4_fixture::SOUND_PAGE | super::phase4_fixture::PIN_PAGE)
            .then(|| public_https(raw)).flatten();
    }
    let url = network_url(raw)?;
    (url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port().is_some_and(|port| port != 0)
        && config.mock_origin() == Some(url.origin())
        && !is_tracker(&url))
    .then_some(url)
}

fn blob_page(config: &PortalConfig, raw: &str) -> Option<Url> {
    if !valid_text(raw) {
        return None;
    }
    // Blob URLs are local objects. Require a non-opaque, allowed embedded origin.
    let origin_url = page(config, raw.strip_prefix("blob:")?)?;
    (origin_url.path() != "/").then_some(origin_url)
}

pub(super) fn download(config: &PortalConfig, source: &Url, raw: &str) -> bool {
    if raw.starts_with("blob:") {
        // A download from a local blob must belong to the current top-level document's origin.
        return blob_page(config, raw).is_some_and(|url| url.origin() == source.origin());
    }
    page(config, raw).is_some()
}

const MAX_DATA_URL_BYTES: usize = 2 * 1024 * 1024;

fn local_about(raw: &str) -> bool {
    let rest = raw
        .strip_prefix("about:blank")
        .or_else(|| raw.strip_prefix("about:srcdoc"));
    rest.is_some_and(|tail| {
        (tail.is_empty() || tail.starts_with(['?', '#']))
            && tail.len() <= MAX_URL_BYTES
            && !tail.chars().any(char::is_control)
    })
}

fn safe_data_resource(raw: &str) -> bool {
    raw.starts_with("data:")
        && raw.len() <= MAX_DATA_URL_BYTES
        && raw.contains(',')
        && !raw.chars().any(|c| c.is_control() && c != '\t')
}

pub(super) fn subframe(config: &PortalConfig, raw: &str) -> bool {
    local_about(raw)
        || (raw.starts_with("blob:") && blob_page(config, raw).is_some())
        || page(config, raw).is_some()
}

pub(super) fn resource(config: &PortalConfig, raw: &str) -> bool {
    // These local resources have no network origin. Never allow them as pages or downloads.
    if local_about(raw) || safe_data_resource(raw) {
        return true;
    }
    if raw.starts_with("blob:") {
        return blob_page(config, raw).is_some();
    }
    page(config, raw).is_some()
}

#[cfg(test)]
#[path = "url_policy_tests.rs"]
mod tests;

#[cfg(windows)]
#[path = "browser_egress.rs"]
mod browser_egress;
#[cfg(windows)]
pub(super) use browser_egress::{
    clear_navigation_note, diagnose_navigation, prepare_browser_route, process_alive,
    release_browser_route, route_changed, verify_browser_route, wait_process_exit,
};
