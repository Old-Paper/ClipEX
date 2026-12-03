// 职责：用隔离夹具验证素材出站地址和代理的失败闭合行为。
// 输入：合成的混合 DNS 集、URL、代理与本机重定向。
// 输出：无公网请求的钉住、禁降级和拒绝断言。
use super::super::super::tests::{fixture, net, uri, Reply};
use super::super::{join_url, parse_url};
use super::*;
use crate::cancel::CancelToken;

#[test]
fn rejects_local_addresses_and_unsound_dns_sets() {
    let good = "1.1.1.1:443".parse().unwrap();
    let good_v6 = "[2606:4700::6810:84e5]:443".parse().unwrap();
    assert_eq!(pin_set([good, good_v6], 443).unwrap(), [good, good_v6]);
    for bad in [
        "127.0.0.1:443",
        "10.2.3.4:443",
        "100.100.20.4:443",
        "169.254.1.1:443",
        "[fc00::1]:443",
        "[::ffff:127.0.0.1]:443",
        "1.1.1.1:80",
    ] {
        assert_eq!(
            pin_set([good, bad.parse().unwrap()], 443).unwrap_err().code,
            "sniffer_blocked_url"
        );
    }
    for raw in [
        "file:///example",
        "http://127.1/",
        "https://2130706433/",
        "https://@example.org/",
        "https://user@example.org/",
        "https://example.org:0/",
        "https://example.org\\@other.org/",
    ] {
        assert_eq!(
            parse_url(raw).unwrap_err().code,
            "sniffer_blocked_url",
            "{raw}"
        );
    }
    assert!(join_url(
        &parse_url("https://example.org/").unwrap(),
        "http://example.org/movie"
    )
    .is_err());
    assert!(!public_domain("one.home.arpa"));
    assert!(!public_domain("fixture.test"));
}

#[test]
fn myinstants_proxy_fails_closed_before_connect() {
    let proxy = ResolvedProxy::manual("http://127.0.0.1:1").unwrap();
    assert_eq!(verified_proxy(&proxy).unwrap_err().code, "sniffer_proxy");
    assert!(verified_proxy(&ResolvedProxy::direct()).is_ok());
}

#[tokio::test]
async fn fixture_accepts_only_registered_host_port_and_rejects_redirect_to_loopback() {
    let (addr, requests) = fixture(vec![Reply {
        status: "302 Found",
        headers: "Location: http://127.0.0.1/pvt\r\nContent-Length: 0\r\n",
        body: b"",
    }])
    .await;
    let cancel = CancelToken::new();
    let net = net(addr, &cancel);
    let wrong = parse_url("http://fixture.test:9/").unwrap();
    assert_eq!(
        net.get(wrong).await.unwrap_err().code,
        "sniffer_blocked_url"
    );
    let fixture_url = parse_url(&uri(addr, "/redirect")).unwrap();
    assert_eq!(
        net.get(fixture_url).await.unwrap_err().code,
        "sniffer_blocked_url"
    );
    assert_eq!(requests.await.unwrap().len(), 1);
}
