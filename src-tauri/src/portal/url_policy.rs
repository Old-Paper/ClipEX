// 职责：隔离浏览器 URL 策略与持久化的版权 URL 契约。
// 输入：浏览器原始 URI、已验证的隔离 Mock 入口与下载所属页面。
// 输出：通过长度、协议、主机和广告规则的浏览器 URL 或拒绝结果。
use url::{Host, Url};

use super::config::PortalConfig;

const MAX_URL_BYTES: usize = 16_384;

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
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.host().is_some() && url.username().is_empty() && url.password().is_none())
        .then_some(url)
}

fn public_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name.contains('.')
                && name != "home.arpa"
                && ![
                    ".localhost",
                    ".local",
                    ".internal",
                    ".home.arpa",
                    ".test",
                    ".invalid",
                ]
                .iter()
                .any(|suffix| name.ends_with(suffix))
        }
        Some(Host::Ipv4(ip)) => {
            let [a, b, _, _] = ip.octets();
            !(ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..=127).contains(&b))
                || (a == 198 && matches!(b, 18 | 19)))
        }
        Some(Host::Ipv6(ip)) => (ip.segments()[0] & 0xe000) == 0x2000,
        None => false,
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
    (url.scheme() == "https" && public_host(&url) && !is_tracker(&url)).then_some(url)
}

pub(super) fn page(config: &PortalConfig, raw: &str) -> Option<Url> {
    if !config.isolated {
        return public_https(raw);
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

pub(super) fn resource(config: &PortalConfig, raw: &str) -> bool {
    // These local resources have no network origin. Never allow them as pages or downloads.
    if matches!(raw, "about:blank" | "about:srcdoc") {
        return true;
    }
    if raw.starts_with("data:") {
        return valid_text(raw) && Url::parse(raw).is_ok_and(|url| url.path().contains(','));
    }
    if raw.starts_with("blob:") {
        return blob_page(config, raw).is_some();
    }
    page(config, raw).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(isolated: bool, mock: Option<&str>) -> PortalConfig {
        PortalConfig {
            isolated,
            mock: mock.map(|url| Url::parse(url).unwrap()),
            #[cfg(windows)]
            proxy: Ok(crate::network_proxy::ResolvedProxy::direct()),
            #[cfg(windows)]
            smoke_proxy_port: None,
            smoke_cdp_port: None,
            smoke_guard_flag: None,
            profile: Default::default(),
        }
    }

    #[test]
    fn browser_routes_share_tracker_and_private_host_rules() {
        let config = config(false, None);
        let source = page(&config, "https://example.com/file").unwrap();
        for blocked in [
            "https://video.istockphoto.com/",
            "https://cdn.shutterstock.com/",
            "https://gettyimages.com./",
            "https://securepubads.doubleclick.net/",
            "https://gettyimages.com%2e/",
            "https://192.168.0.5/",
            "https://0x7f000001/",
            "https://[::ffff:127.0.0.1]/",
            "https://home.arpa/",
        ] {
            assert!(page(&config, blocked).is_none(), "{blocked}");
            assert!(!resource(&config, blocked), "{blocked}");
            assert!(!download(&config, &source, blocked), "{blocked}");
        }
        for allowed in [
            "https://notgettyimages.com/",
            "https://gettyimages.com.example.org/",
            "https://8.8.8.8/",
            "https://cdn.example.org/Audio%20Track.mp3",
        ] {
            assert!(page(&config, allowed).is_some(), "{allowed}");
            assert!(resource(&config, allowed), "{allowed}");
            assert!(download(&config, &source, allowed), "{allowed}");
        }
    }

    #[test]
    fn isolated_routes_match_only_the_configured_mock_origin() {
        let config = config(true, Some("http://127.0.0.1:8123/"));
        let local = "http://127.0.0.1:8123/Audio%20Track.mp3";
        let source = page(&config, local).unwrap();
        assert!(resource(&config, local));
        assert!(download(&config, &source, local));
        for blocked in [
            "http://127.0.0.1:8123/__clipex_portal_mock_ad?file=audio",
            "http://127.0.0.1:8124/download",
            "http://127.0.0.2:8123/download",
            "http://localhost:8123/download",
            "http://[::1]:8123/download",
            "https://127.0.0.1:8123/download",
            "https://example.com/",
        ] {
            assert!(page(&config, blocked).is_none(), "{blocked}");
            assert!(!resource(&config, blocked), "{blocked}");
            assert!(!download(&config, &source, blocked), "{blocked}");
        }
        let no_mock = PortalConfig { mock: None, ..config };
        assert!(page(&no_mock, local).is_none());
        assert!(!resource(&no_mock, local));
    }

    #[test]
    fn local_resource_exceptions_do_not_widen_navigation_or_downloads() {
        let config = config(false, None);
        let source = page(&config, "https://example.com/media").unwrap();
        let blob = "blob:https://example.com/07e56a15-98a5-4910-96b2-3052c1df3566";
        assert!(download(&config, &source, blob));
        assert!(resource(&config, blob));
        assert!(page(&config, blob).is_none());
        for resource_only in ["about:blank", "about:srcdoc", "data:image/png;base64,AA=="] {
            assert!(resource(&config, resource_only));
            assert!(page(&config, resource_only).is_none());
            assert!(!download(&config, &source, resource_only));
        }
        for blocked in [
            "blob:https://other.example.com/id",
            "blob:https://example.com:8443/id",
            "blob:https://192.168.0.3/id",
            "blob:null/id",
            "blob:file:///id",
        ] {
            assert!(!download(&config, &source, blocked), "{blocked}");
        }
        assert!(!resource(&config, "blob:null/id"));
        assert!(!resource(&config, "about:config"));
    }
}
