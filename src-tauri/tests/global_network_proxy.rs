// 职责：验证应用代理的兼容迁移、原子保存和实际 HTTP 路由。
// 输入：仅 TEMP 设置、回环代理和回环源站；测试域名不做公网 DNS。
// 输出：应用代理优先、代理不可用不直连、回环旁路的断言。
use std::{
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, TcpListener},
    thread,
    time::Duration,
};

use clipex_lib::{
    models::{AppSettings, NetworkProxyConfig, ProxyMode},
    network_proxy::{effective, resolve},
    state::AppState,
};

#[test]
fn legacy_port_becomes_global_default_and_new_setting_wins() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("config.json"),
        br#"{"sync":{"proxy_mode":"manual","manual_proxy_port":17890,"future":true}}"#,
    )
    .unwrap();
    let app = AppState::open(dir.path().to_owned(), None).unwrap();
    let original = app.settings.read().unwrap().clone();
    assert_eq!(original.network_proxy, None);
    let legacy = effective(&original);
    assert_eq!(
        resolve(&legacy).unwrap().https(),
        Some("http://127.0.0.1:17890")
    );

    let invalid = AppSettings {
        network_proxy: Some(NetworkProxyConfig {
            mode: ProxyMode::Manual,
            manual_url: Some("http://name:synthetic@proxy.invalid".into()),
            ..Default::default()
        }),
        ..original.clone()
    };
    assert_eq!(
        app.update_settings(invalid).unwrap_err().code,
        "invalid_proxy"
    );
    assert_eq!(effective(&clipex_lib::settings::load(dir.path())), legacy);

    let explicit = AppSettings {
        network_proxy: Some(NetworkProxyConfig {
            mode: ProxyMode::Manual,
            manual_url: Some("HTTP://LOCALHOST:19000/".into()),
            ..Default::default()
        }),
        ..original.clone()
    };
    app.update_settings(explicit).unwrap();
    let saved = app.update_settings(original).unwrap();
    assert_eq!(saved.sync.extra["future"], true);
    assert_eq!(saved.sync.proxy_mode, ProxyMode::Manual);
    assert_eq!(
        resolve(&effective(&saved)).unwrap().https(),
        Some("http://localhost:19000")
    );
    assert_eq!(clipex_lib::settings::load(dir.path()), saved);
}

#[test]
fn explicit_routes_survive_reload_and_do_not_inherit_legacy_proxy() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("config.json"),
        br#"{"sync":{"proxy_mode":"manual","manual_proxy_port":18765}}"#,
    ).unwrap();
    let app = AppState::open(dir.path().to_owned(), None).unwrap();
    for mode in [ProxyMode::Direct, ProxyMode::System, ProxyMode::Manual] {
        let previous = app.settings.read().unwrap().clone();
        app.update_settings(AppSettings {
            network_proxy: Some(NetworkProxyConfig {
                mode, manual_url: Some("HTTP://LOCALHOST:19231/".into()), ..Default::default()
            }),
            ..previous
        }).unwrap();
        // Read the isolated file anew exactly as startup does; never consult host settings.
        let restarted = effective(&clipex_lib::settings::load(dir.path()));
        assert_eq!(restarted.mode, mode);
        assert_eq!(restarted.manual_url.as_deref(),
            (mode == ProxyMode::Manual).then_some("http://localhost:19231"));
        if mode == ProxyMode::Direct {
            assert_eq!(resolve(&restarted).unwrap().child_proxies(), (None, None));
        }
    }
}

fn listener() -> TcpListener {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
}

fn reply(listener: TcpListener) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let start = std::time::Instant::now();
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(pair) => break pair,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && start.elapsed() < Duration::from_secs(4) =>
                {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(e) => panic!("fixture accept: {e}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        stream
            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
            .unwrap();
        first
    })
}

#[tokio::test]
async fn rust_client_routes_external_targets_without_direct_fallback() {
    let proxy = listener();
    let origin = listener();
    // Override resolution: any mistaken direct request would reach this synthetic loopback source.
    let target = origin.local_addr().unwrap();
    let route = resolve(&NetworkProxyConfig {
        mode: ProxyMode::Manual,
        manual_url: Some(format!("http://{}", proxy.local_addr().unwrap())),
        ..Default::default()
    })
    .unwrap();
    let client = route
        .apply_client(
            reqwest::Client::builder()
                .resolve("proxy-fixture.invalid", target)
                .timeout(Duration::from_secs(3)),
        )
        .unwrap()
        .build()
        .unwrap();
    let proxy_reply = reply(proxy);
    let remote = format!("http://proxy-fixture.invalid:{}/asset", target.port());
    assert_eq!(client.get(&remote).send().await.unwrap().status(), 204);
    assert_eq!(
        proxy_reply.join().unwrap(),
        format!("GET {remote} HTTP/1.1\r\n")
    );

    // The origin now proves both assertions: it receives no direct fallback, and it does
    // receive the intentionally local request even with a failed proxy configured.
    assert!(client.get(&remote).send().await.is_err());
    let origin_reply = reply(origin);
    assert_eq!(
        client
            .get(format!("http://{target}/local"))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(origin_reply.join().unwrap(), "GET /local HTTP/1.1\r\n");
}
