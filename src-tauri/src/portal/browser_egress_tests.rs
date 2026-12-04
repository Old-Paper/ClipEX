// 职责：离线验证出口只接受匹配的 HTTPS 隧道与完整公网地址集。
// 输入：内存请求头、固定模拟 DNS 列表与模拟浏览器参数。
// 输出：拒绝错误路由、不安全端口与重复覆盖的回归证据。
use super::{tunnel, verify};
use std::{ffi::OsString, net::SocketAddr};

// Run with hostile proxy environment in a child so parallel tests and Windows settings stay untouched.
#[test]
fn startup_routes_respect_explicit_choice_and_public_host_policy() {
    const MARK: &str = "CLIPEX_TEST_EXPLICIT_ROUTES";
    if std::env::var_os(MARK).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().expect("named test"),
            ])
            .env(MARK, "1")
            .env("HTTPS_PROXY", "http://127.0.0.1:1")
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("ALL_PROXY", "http://127.0.0.1:1")
            .env("NO_PROXY", "*")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    use crate::models::{NetworkProxyConfig, ProxyMode};
    use crate::portal::{
        config::PortalConfig,
        url_policy,
        webview_proxy::{select, Route},
    };
    for mode in [ProxyMode::Direct, ProxyMode::Manual] {
        let cfg = PortalConfig::new(Default::default(), false, || NetworkProxyConfig {
            mode,
            manual_url: Some("http://127.0.0.1:18765".into()),
            ..Default::default()
        })
        .unwrap();
        match (mode, select(&cfg).unwrap()) {
            (ProxyMode::Direct, Route::PinnedDirect) => {}
            (ProxyMode::Manual, Route::Explicit(switches)) => assert!(switches
                .command_line()
                .contains("https=http://127.0.0.1:18765")),
            _ => panic!("wrong production route"),
        }
        for site in [
            "https://pixabay.com/",
            "https://www.myinstants.com/",
            "https://www.pinterest.com/",
        ] {
            assert!(url_policy::page(&cfg, site).is_some());
            assert!(url_policy::resource(&cfg, site));
        }
        for url in [
            "https://127.0.0.1/",
            "https://localhost/",
            "https://[::1]/",
            "https://10.0.0.1/",
            "https://172.16.1.2/",
            "https://192.168.1.2/",
            "https://169.254.1.2/",
            "https://printer.local/",
            "file:///test",
        ] {
            assert!(url_policy::page(&cfg, url).is_none());
            assert!(!url_policy::resource(&cfg, url));
        }
    }
}

#[test]
fn accepts_only_matching_connect_authority() {
    let header =
        |target: &str, host: &str| format!("CONNECT {target} HTTP/1.1\r\nHost: {host}\r\n\r\n");
    assert!(tunnel::target(header("example.org:443", "example.org:443").as_bytes()).is_ok());
    for (target, host) in [
        ("example.org:443", "different.example:443"),
        ("127.0.0.1:443", "127.0.0.1:443"),
        ("example.org:80", "example.org:80"),
    ] {
        assert!(tunnel::target(header(target, host).as_bytes()).is_err());
    }
}

#[test]
fn rejects_entire_mixed_answer_before_connecting() {
    let public: SocketAddr = "1.1.1.1:443".parse().unwrap();
    let private: SocketAddr = "10.0.0.1:443".parse().unwrap();
    assert_eq!(tunnel::checked([public]).unwrap(), vec![public]);
    assert!(tunnel::checked([public, private]).is_err());
    assert!(tunnel::checked([]).is_err());
}

#[test]
fn proxy_switches_must_be_unique_and_complete() {
    let expected = ["--disable-quic", "--proxy-server=http://fixture.invalid"];
    let mut args = vec![OsString::from("browser")];
    args.extend(expected.iter().map(OsString::from));
    assert!(verify::switches(&args, &expected).is_ok());
    for extra in [
        expected[0],
        "--no-proxy-server",
        "--ignore-certificate-errors",
    ] {
        let mut altered = args.clone();
        altered.push(extra.into());
        assert!(verify::switches(&altered, &expected).is_err());
    }
}
