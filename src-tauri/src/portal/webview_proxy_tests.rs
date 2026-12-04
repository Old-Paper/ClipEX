// 职责：检查素材网启动快照生成的直连、受信代理和验收专用出口。
// 输入：固定代理地址、错误类型、控制器网关端口，不读取或修改机器设置。
// 输出：无隐式回退/回环旁路、协议隔离、代理参数不可注入的断言。
use super::*;

#[test]
fn direct_snapshot_requires_pinned_gateway_not_system_routing() {
    assert!(matches!(configured_route(Ok(&ResolvedProxy::direct())), Ok(Route::PinnedDirect)));
    let args = pinned_direct(8123);
    assert!(args.expected().contains(&"--proxy-server=http://127.0.0.1:8123"));
    assert!(args.expected().contains(&"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"));
    assert!(args.command_line().contains("\"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\""));
    assert!(args.expected().contains(&NO_BYPASS));
}

#[test]
fn trusted_proxy_handles_only_https_with_no_implicit_bypass_or_fallback() {
    for (raw, expected) in [
        ("http://127.0.0.1:8123", "http://127.0.0.1:8123"),
        ("https://proxy.example.org", "https://proxy.example.org"),
        ("socks5h://[::1]:1080", "socks5://[::1]:1080"),
    ] {
        let proxy = ResolvedProxy::manual(raw).unwrap();
        let Route::Explicit(args) = configured_route(Ok(&proxy)).unwrap() else { panic!("unexpected direct route") };
        let switches: [&str; 6] = [
            &format!("--proxy-server=http=http://{BLOCKED}:1;https={expected};socks=http://{BLOCKED}:1"),
            NO_BYPASS, &format!("--host-resolver-rules=MAP {BLOCKED} ~NOTFOUND"),
            "--dns-prefetch-disable", NO_UDP, "--disable-quic",
        ];
        assert_eq!(args.expected(), switches);
        assert!(!args.command_line().contains("direct://"));
    }
}

#[test]
fn invalid_or_automatic_system_resolution_never_selects_direct() {
    for (err, code) in [
        (ProxyError::SystemSettings, "invalid_proxy"),
        (ProxyError::AutomaticProxy, "automatic_proxy_unsupported"),
        (ProxyError::InvalidUrl, "invalid_proxy"),
    ] {
        assert!(matches!(configured_route(Err(&err)), Err(issue) if issue.code == code));
    }
}

#[test]
fn endpoint_cannot_inject_chromium_proxy_rules_or_switches() {
    for endpoint in [
        "http://proxy.test,direct://", "http://proxy.test;https=direct://",
        "http://proxy.test=direct", "http://proxy.test --no-proxy-server", "http://proxy.test\"",
    ] {
        assert_eq!(chromium_endpoint(endpoint).unwrap_err().code, "invalid_proxy");
    }
}

#[test]
fn isolated_route_has_only_its_exact_optional_mock_bypass() {
    assert_eq!(isolated_route(None, None).expected()[1], NO_BYPASS);
    assert_eq!(isolated_route(Some(8123), None).expected()[1], "--proxy-bypass-list=<-loopback>;http://127.0.0.1:8123");
    assert_eq!(isolated_route(Some(8123), Some(8125)).expected()[..2], [
        "--proxy-server=http=http://127.0.0.1:8125;https=http://127.0.0.1:8125;socks=http://127.0.0.1:8125",
        NO_BYPASS,
    ]);
}
