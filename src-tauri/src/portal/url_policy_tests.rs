// 职责：离线验证浏览器准入规则与隔离启动边界。
// 输入：合成 URI、隔离模拟配置，不查询 DNS。
// 输出：页面、下载及子资源的允许或拒绝断言。
use super::*;

fn config(isolated: bool, mock: Option<&str>) -> PortalConfig {
    PortalConfig {
        isolated,
        phase4_fixture: None,
        mock: mock.map(|url| Url::parse(url).unwrap()),
        #[cfg(windows)]
        proxy: std::sync::Arc::new(|| crate::models::NetworkProxyConfig {
            mode: crate::models::ProxyMode::Direct,
            ..Default::default()
        }),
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

    let large_font = format!("data:font/woff2;base64,{}", "A".repeat(16_384));
    let inline_svg = "data:image/svg+xml,<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
    assert!(resource(&config, &large_font));
    assert!(resource(&config, inline_svg));
    assert!(!subframe(&config, inline_svg));
    assert!(subframe(&config, "about:blank#turnstile"));
    assert!(subframe(&config, "about:srcdoc?challenge=1"));
    assert!(subframe(&config, blob));
}
