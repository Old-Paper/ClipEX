// 职责：离线验证出口只接受匹配的 HTTPS 隧道与完整公网地址集。
// 输入：内存请求头、固定模拟 DNS 列表与模拟浏览器参数。
// 输出：拒绝错误路由、不安全端口与重复覆盖的回归证据。
use super::{tunnel, verify};
use std::{ffi::OsString, net::SocketAddr};

#[test]
fn accepts_only_matching_connect_authority() {
    let header = |target: &str, host: &str| {
        format!("CONNECT {target} HTTP/1.1\r\nHost: {host}\r\n\r\n")
    };
    assert!(tunnel::target(header("example.org:443", "example.org:443").as_bytes()).is_ok());
    for (target, host) in [("example.org:443", "different.example:443"),
        ("127.0.0.1:443", "127.0.0.1:443"), ("example.org:80", "example.org:80")] {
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
    for extra in [expected[0], "--no-proxy-server", "--ignore-certificate-errors"] {
        let mut altered = args.clone();
        altered.push(extra.into());
        assert!(verify::switches(&altered, &expected).is_err());
    }
}
