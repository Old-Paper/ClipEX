// 职责：用本机 HTTP 夹具核验 Drive 首次查找、创建与诊断。
// 输入：合成令牌、目录名以及模拟的分页、成功和错误响应。
// 输出：固定阶段、错误码、脱敏和无误创建的回归断言。
use std::time::Duration;

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};
use url::Url;

use super::*;

pub(in crate::sync) const TOKEN: &str = "synthetic_bearer_for_drive";
const EMPTY: &str = r##"{"kind":"drive#fileList"}"##;
const FOLDER_JSON: &str =
    r#"{"id":"root-id_92","mimeType":"application/vnd.google-apps.folder","trashed":false}"#;

pub(in crate::sync) struct Request {
    pub(in crate::sync) method: String,
    pub(in crate::sync) target: String,
    pub(in crate::sync) headers: String,
    body: Vec<u8>,
}

async fn read_request(stream: &mut TcpStream) -> Request {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
        assert!(head.len() < 16 * 1024);
    }
    let headers = String::from_utf8(head).unwrap();
    let mut request_line = headers.lines().next().unwrap().split_ascii_whitespace();
    let method = request_line.next().unwrap().to_owned();
    let target = request_line.next().unwrap().to_owned();
    let len = headers
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .map_or(0, |(_, value)| value.trim().parse().unwrap());
    assert!(len < 16 * 1024);
    let mut body = vec![0; len];
    stream.read_exact(&mut body).await.unwrap();
    Request {
        method,
        target,
        headers,
        body,
    }
}

pub(in crate::sync) async fn server(
    replies: Vec<(u16, String)>,
) -> (String, JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/drive/v3/files", listener.local_addr().unwrap());
    let job = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, body) in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_request(&mut stream).await;
            let response = format!(
                "HTTP/1.1 {status} Mock\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len(),
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            requests.push(request);
        }
        let unexpected = timeout(Duration::from_millis(75), listener.accept()).await;
        assert!(
            unexpected.is_err(),
            "unexpected request after final response"
        );
        requests
    });
    (endpoint, job)
}

async fn resolve(endpoint: &str, root: &str) -> Result<String, IpcError> {
    let client = client(&ResolvedProxy::direct()).unwrap();
    timeout(
        Duration::from_secs(5),
        resolve_with(&client, endpoint, root, TOKEN, &CancelToken::new()),
    )
    .await
    .unwrap()
}

pub(in crate::sync) async fn recorded(job: JoinHandle<Vec<Request>>) -> Vec<Request> {
    timeout(Duration::from_secs(5), job).await.unwrap().unwrap()
}

#[tokio::test]
async fn drive_requests_use_the_global_proxy_client() {
    let (proxy, job) = server(vec![(502, String::new())]).await;
    let endpoint = Url::parse(&proxy).unwrap();
    let route = crate::network_proxy::resolve(&crate::models::NetworkProxyConfig {
        mode: crate::models::ProxyMode::Manual,
        manual_url: Some(endpoint.origin().ascii_serialization()),
        ..Default::default()
    })
    .unwrap();
    let request = build_client(
        &route,
        Client::builder().resolve("drive-fixture.invalid", "127.0.0.1:9".parse().unwrap()),
    )
    .unwrap()
    .get("https://drive-fixture.invalid/drive/v3/files");
    assert!(timeout(Duration::from_secs(3), request.send())
        .await
        .unwrap()
        .is_err());
    let requests = recorded(job).await;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "CONNECT");
    assert_eq!(requests[0].target, "drive-fixture.invalid:443");
}

#[tokio::test]
async fn drive_empty_list_creates_once_with_escaped_query_and_bearer() {
    let (endpoint, job) = server(vec![(200, EMPTY.into()), (200, FOLDER_JSON.into())]).await;
    let root = r"备份 O'Neil\照片 & status";
    assert_eq!(resolve(&endpoint, root).await.unwrap(), "root-id_92");
    let requests = recorded(job).await;
    let [list, create] = requests.as_slice() else {
        panic!("expected list and create");
    };
    assert_eq!(list.method, "GET");
    assert_eq!(create.method, "POST");
    for request in [list, create] {
        assert!(request.headers.lines().any(|line| {
            line.split_once(':').is_some_and(|(header, value)| {
                header.eq_ignore_ascii_case("authorization")
                    && value.trim() == format!("Bearer {TOKEN}")
            })
        }));
        assert!(!request.target.contains(TOKEN));
    }
    let url = Url::parse(&format!("http://localhost{}", list.target)).unwrap();
    let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
    assert_eq!(
        query.get("q").unwrap(),
        r"'root' in parents and mimeType = 'application/vnd.google-apps.folder' and name = '备份 O\'Neil\\照片 & status'"
    );
    assert_eq!(query.get("pageSize").unwrap(), "2");
    assert_eq!(query.get("fields").unwrap(), LIST_FIELDS);
    let body: serde_json::Value = serde_json::from_slice(&create.body).unwrap();
    assert_eq!(body, serde_json::json!({"name": root, "mimeType": FOLDER}));
}

#[tokio::test]
async fn drive_partial_pages_must_confirm_unique_match_before_use() {
    let (endpoint, job) = server(vec![
        (
            200,
            r##"{"kind":"drive#fileList","nextPageToken":"opaque+/="}"##.into(),
        ),
        (200, format!(r#"{{"files":[{FOLDER_JSON}]}}"#)),
    ])
    .await;
    assert_eq!(
        resolve(&endpoint, "ClipEX_Backup").await.unwrap(),
        "root-id_92"
    );
    let requests = recorded(job).await;
    assert!(requests.iter().all(|request| request.method == "GET"));
    let url = Url::parse(&format!("http://localhost{}", requests[1].target)).unwrap();
    assert!(url
        .query_pairs()
        .any(|(k, v)| k == "pageToken" && v == "opaque+/="));
}

#[tokio::test]
async fn drive_rejects_malformed_incomplete_and_ambiguous_lists_without_creating() {
    for (body, code) in [
        ("{}".into(), "drive_response_invalid"),
        (" ".repeat(MAX_RESPONSE + 1), "drive_response_invalid"),
        (
            r#"{"files":[],"incompleteSearch":true}"#.into(),
            "drive_root_search_incomplete",
        ),
        (
            format!(r#"{{"files":[{FOLDER_JSON},{FOLDER_JSON}]}}"#),
            "drive_root_ambiguous",
        ),
    ] {
        let (endpoint, job) = server(vec![(200, body)]).await;
        let error = resolve(&endpoint, "ClipEX_Backup").await.unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(recorded(job).await[0].method, "GET");
    }
}

#[tokio::test]
async fn drive_errors_use_fixed_codes_and_stage_without_untrusted_details() {
    let secret = "do_not_echo_synthetic_private_text";
    let cases = [
        (
            403,
            r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"SERVICE_DISABLED"}],"message":"VALUE"}}"#,
            "drive_api_disabled",
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"insufficientPermissions","message":"VALUE"}]}}"#,
            "drive_scope_insufficient",
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"userRateLimitExceeded","message":"VALUE"}]}}"#,
            "drive_rate_limited",
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"storageQuotaExceeded","message":"VALUE"}]}}"#,
            "drive_quota_exceeded",
        ),
        (
            403,
            r#"{"error":{"message":"SERVICE_DISABLED VALUE"}}"#,
            "drive_permission_denied",
        ),
        (401, "VALUE", "oauth_reauthorize"),
        (400, "VALUE", "drive_request_rejected"),
        (407, "VALUE", "drive_proxy_auth"),
        (429, "VALUE", "drive_rate_limited"),
        (504, "VALUE", "drive_timeout"),
        (503, "VALUE", "drive_root_unavailable"),
    ];
    for (status, body, code) in cases {
        let (endpoint, job) = server(vec![(status, body.replace("VALUE", secret))]).await;
        let error = resolve(&endpoint, secret).await.unwrap_err();
        assert_eq!(error.code, code);
        assert!(error.message.starts_with("查找备份目录失败："));
        let wire = serde_json::to_string(&error).unwrap();
        for sensitive in [secret, TOKEN, &endpoint] {
            assert!(!wire.contains(sensitive));
        }
        assert_eq!(recorded(job).await[0].method, "GET");
    }

    let (endpoint, job) = server(vec![(200, EMPTY.into()), (400, secret.into())]).await;
    let error = resolve(&endpoint, secret).await.unwrap_err();
    assert_eq!(error.code, "drive_root_create_failed");
    assert!(error.message.starts_with("创建备份目录失败："));
    assert!(!error.message.contains(secret));
    assert_eq!(recorded(job).await[1].method, "POST");
}

#[tokio::test]
async fn drive_honors_explicit_proxy_and_does_not_start_after_cancellation() {
    let (endpoint, job) = server(vec![(407, "not forwarded".into())]).await;
    let (proxy_addr, _) = endpoint.rsplit_once("/drive/v3/files").unwrap();
    let proxy = ResolvedProxy::manual(proxy_addr).unwrap();
    let client = client(&proxy).unwrap();
    let target = "http://drive.fixture.invalid/drive/v3/files";
    let cancel = CancelToken::new();
    let error = timeout(
        Duration::from_secs(5),
        resolve_with(&client, target, "ClipEX_Backup", TOKEN, &cancel),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(error.code, "drive_proxy_auth");
    let first = recorded(job).await;
    assert!(first[0].target.starts_with(target));

    let (endpoint, job) = server(vec![]).await;
    cancel.cancel();
    let error = resolve_with(&client, &endpoint, "ClipEX_Backup", TOKEN, &cancel)
        .await
        .unwrap_err();
    assert_eq!(error.code, "sync_cancelled");
    assert!(recorded(job).await.is_empty());
}

#[tokio::test]
async fn drive_trashed_name_match_does_not_create_replacement() {
    let folder = FOLDER_JSON.replace("false", "true");
    let (endpoint, job) = server(vec![(200, format!(r#"{{"files":[{folder}]}}"#))]).await;
    let error = resolve(&endpoint, "ClipEX_Backup").await.unwrap_err();
    assert_eq!(error.code, "remote_root_trashed");
    assert_eq!(recorded(job).await[0].method, "GET");
}
