// 职责：在本地假浏览器与假 Google 服务中验证 OAuth 边界。
// 输入：合成凭据、loopback-only 端点与可压缩的测试截止时间。
// 输出：验证 PKCE、回调校验、取消／超时清理及续期结果。
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::*;

const CLIENT_ID: &str = "synthetic.apps.googleusercontent.com";
const CLIENT_SECRET: &str = "synthetic-secret";
const TOKEN_REPLY: &str = r#"{"access_token":"mock-access","refresh_token":"mock-refresh","expires_in":3600,"token_type":"Bearer"}"#;
const REFRESH_REPLY: &str =
    r#"{"access_token":"mock-refreshed","expires_in":3600,"token_type":"Bearer"}"#;
const USER_REPLY: &str = r#"{"sub":"mock-subject","email":"mock@example.invalid","name":"Mock"}"#;

async fn mock(
    replies: Vec<(&'static str, &'static str)>,
) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let job = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, body) in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_mock_request(&mut stream).await;
            let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
            requests.push(request);
        }
        requests
    });
    (base, job)
}

async fn read_mock_request(stream: &mut TcpStream) -> String {
    let mut data = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let read = stream.read(&mut buf).await.unwrap();
        assert_ne!(read, 0);
        data.extend_from_slice(&buf[..read]);
        assert!(data.len() <= 16 * 1024);
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let headers = std::str::from_utf8(&data[..end]).unwrap();
            let len = headers
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .map_or(0, |(_, raw)| raw.trim().parse::<usize>().unwrap());
            if data.len() >= end + 4 + len {
                return String::from_utf8(data).unwrap();
            }
        }
    }
}

fn query(url: &Url) -> HashMap<String, String> {
    url.query_pairs().into_owned().collect()
}

fn endpoint(base: &str) -> Endpoints<'_> {
    Endpoints {
        token: base,
        userinfo: base,
        revoke: base,
    }
}

async fn browser_get(url: &Url) -> String {
    let host = format!("127.0.0.1:{}", url.port().unwrap());
    let mut stream = TcpStream::connect(&host).await.unwrap();
    let req = format!(
        "GET {}?{} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n",
        url.path(),
        url.query().unwrap()
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

fn callback(redirect: &Url, state: &str, code: &str) -> Url {
    let mut url = redirect.clone();
    url.query_pairs_mut()
        .append_pair("state", state)
        .append_pair("code", code);
    url
}

async fn assert_listener_closed(url: &Url) {
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, url.port().unwrap());
    // Prove that this exact address can be listened on again; Windows can take longer
    // than the old connect probe's deadline to report a refusal on a closed port.
    TcpListener::bind(addr)
        .await
        .expect("OAuth callback listener did not release its loopback port");
}

#[tokio::test]
async fn valid_pkce_exchange_ignores_wrong_state_bad_path_and_duplicate_code() {
    let (base, server) = mock(vec![("200 OK", TOKEN_REPLY), ("200 OK", USER_REPLY)]).await;
    let launch_info = Arc::new(Mutex::new(None));
    let browser_finish = Arc::new(Mutex::new(None));
    let proxy = ResolvedProxy::direct();
    let cancel = CancelToken::new();
    let record = run_connect(
        CLIENT_ID,
        CLIENT_SECRET,
        &proxy,
        &cancel,
        Duration::from_secs(5),
        &endpoint(&base),
        {
            let launch_info = Arc::clone(&launch_info);
            let browser_finish = Arc::clone(&browser_finish);
            move |url| async move {
                assert_eq!(url.host_str(), Some("accounts.google.com"));
                assert_eq!(url.scheme(), "https");
                let params = query(&url);
                let redirect = Url::parse(&params["redirect_uri"]).unwrap();
                assert_eq!(params["scope"], SCOPES);
                assert_eq!(params["code_challenge_method"], "S256");
                assert_eq!(params["access_type"], "offline");
                assert_eq!(redirect.host_str(), Some("127.0.0.1"));
                *launch_info.lock().unwrap() = Some((params.clone(), redirect.clone()));
                *browser_finish.lock().unwrap() = Some(tokio::spawn(async move {
                    let good = callback(&redirect, &params["state"], "mock-code");
                    let mut wrong_path = good.clone();
                    wrong_path.set_path("/unauthorized");
                    let mut ambiguous = good.clone();
                    ambiguous
                        .query_pairs_mut()
                        .append_pair("code", "duplicate-code");
                    for url in [
                        callback(&redirect, "wrong-state", "mock-code"),
                        wrong_path,
                        ambiguous,
                    ] {
                        let html = browser_get(&url).await;
                        assert!(html.starts_with("HTTP/1.1 400"));
                        assert!(!html.contains("mock-code"));
                    }
                    let html = browser_get(&good).await;
                    assert!(html.starts_with("HTTP/1.1 200"));
                    assert!(html.contains("Referrer-Policy: no-referrer"));
                    assert!(!html.contains("mock-code"));
                }));
                Ok(())
            }
        },
    )
    .await
    .unwrap();
    let browser = browser_finish.lock().unwrap().take().unwrap();
    browser.await.unwrap();
    let (params, redirect) = launch_info.lock().unwrap().take().unwrap();
    assert_listener_closed(&redirect).await;
    let requests = server.await.unwrap();
    let (_, encoded) = requests[0].split_once("\r\n\r\n").unwrap();
    let form: HashMap<_, _> = url::form_urlencoded::parse(encoded.as_bytes())
        .into_owned()
        .collect();
    assert_eq!(form["client_id"], CLIENT_ID);
    assert_eq!(form["client_secret"], CLIENT_SECRET);
    assert_eq!(form["grant_type"], "authorization_code");
    assert_eq!(form["redirect_uri"], redirect.as_str());
    assert_eq!(form["code"], "mock-code");
    assert_ne!(form["code_verifier"], params["state"]);
    assert_eq!(form["code_verifier"].len(), 43);
    assert_eq!(params["state"].len(), 43);
    assert_eq!(
        params["code_challenge"],
        URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()))
    );
    assert!(requests[1]
        .to_ascii_lowercase()
        .contains("authorization: bearer mock-access"));
    assert_eq!(record.subject, "mock-subject");
    assert_eq!(record.refresh_token, "mock-refresh");
}

#[tokio::test]
async fn cancel_and_timeout_close_bound_listener() {
    const UNUSED: &str = "http://127.0.0.1:1";
    for should_cancel in [true, false] {
        let mut redirect = None;
        let cancel = CancelToken::new();
        let result = run_connect(
            CLIENT_ID,
            CLIENT_SECRET,
            &ResolvedProxy::direct(),
            &cancel,
            Duration::from_millis(100),
            &endpoint(UNUSED),
            |url| {
                redirect = Some(Url::parse(&query(&url)["redirect_uri"]).unwrap());
                if should_cancel {
                    cancel.cancel();
                }
                async { Ok(()) }
            },
        )
        .await;
        let expected = if should_cancel {
            OAuthError::Cancelled
        } else {
            OAuthError::TimedOut
        };
        assert!(matches!(result, Err(err) if err == expected));
        assert_listener_closed(&redirect.unwrap()).await;
    }
}

#[tokio::test]
async fn provider_denial_consumes_matched_state_and_closes_listener() {
    const UNUSED: &str = "http://127.0.0.1:1";
    let mut opened = None;
    let mut browser = None;
    let result = run_connect(
        CLIENT_ID,
        CLIENT_SECRET,
        &ResolvedProxy::direct(),
        &CancelToken::new(),
        Duration::from_secs(5),
        &endpoint(UNUSED),
        |url| {
            let params = query(&url);
            let redirect = Url::parse(&params["redirect_uri"]).unwrap();
            opened = Some(redirect.clone());
            let mut denied = redirect;
            denied
                .query_pairs_mut()
                .append_pair("state", &params["state"])
                .append_pair("error", "example-denial-message");
            browser = Some(tokio::spawn(async move {
                let html = browser_get(&denied).await;
                assert!(html.starts_with("HTTP/1.1 400"));
                assert!(!html.contains("example-denial-message"));
            }));
            async { Ok(()) }
        },
    )
    .await;
    assert!(matches!(result, Err(OAuthError::Denied)));
    browser.unwrap().await.unwrap();
    assert_listener_closed(&opened.unwrap()).await;
}

#[path = "oauth_refresh_tests.rs"]
mod refresh;
