// 职责：用注入 DNS 钉住地址的回环夹具回归素材传输和预览。
// 输入：本地合成 HTTP 响应、伪造媒体及非公开地址。
// 输出：回退、头部、拒绝条件和失败后暂存清理断言。
use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::*;

struct Reply {
    status: &'static str,
    headers: &'static str,
    body: &'static [u8],
}

async fn fixture(replies: Vec<Reply>) -> (SocketAddr, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                let count = stream.read(&mut buf).await.unwrap();
                assert!(count > 0 && request.len() < 8192);
                request.extend_from_slice(&buf[..count]);
            }
            requests.push(String::from_utf8(request).unwrap().to_ascii_lowercase());
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 {}\r\n{}Connection: close\r\n\r\n",
                        response.status, response.headers
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            stream.write_all(response.body).await.unwrap();
            stream.shutdown().await.unwrap();
        }
        requests
    });
    (address, task)
}

fn net(address: SocketAddr, cancel: &CancelToken) -> Net<'_> {
    let mut net = Net::new(
        &uri(address, "/article?secret=1#private"),
        cancel,
        Duration::from_secs(5),
    );
    net.fixture = Some(address);
    net
}

fn uri(address: SocketAddr, path: &str) -> String {
    format!("http://fixture.test:{}{path}", address.port())
}

#[tokio::test]
async fn forbidden_and_missing_fall_back_and_use_response_mime() {
    let bytes = b"asset";
    let (address, task) = fixture(vec![
        Reply {
            status: "403 Forbidden",
            headers: "Content-Length: 0\r\nSet-Cookie: secret=1\r\n",
            body: b"",
        },
        Reply {
            status: "404 Not Found",
            headers: "Content-Length: 0\r\n",
            body: b"",
        },
        Reply {
            status: "200 OK",
            headers: "Content-Type: Audio/MPEG; x=1\r\nContent-Length: 5\r\n",
            body: bytes,
        },
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("candidate.part");
    let candidates = [
        uri(address, "/forbidden"),
        uri(address, "/missing"),
        uri(address, "/asset.jpeg"),
    ];
    let cancel = CancelToken::new();
    let result = download_with(&candidates, &file, None, &net(address, &cancel))
        .await
        .unwrap();
    assert_eq!(
        (result.extension, result.media_type),
        (".mp3", MediaType::Audio)
    );
    assert_eq!(std::fs::read(file).unwrap(), bytes);
    let requests = task.await.unwrap();
    for (request, path) in requests.iter().zip(["forbidden", "missing", "asset.jpeg"]) {
        assert!(
            request.starts_with(&format!("get /{path} http/1.1")),
            "{request}"
        );
        assert!(request.contains(&format!("referer: {}\r\n", uri(address, "/article"))));
        assert!(request.contains("user-agent: mozilla/5.0"));
        assert!(!request.contains("cookie:") && !request.contains("secret"));
    }
}

#[test]
fn rejects_local_and_non_http_url_forms_before_dialing() {
    for url in [
        "file:///example",
        "http://127.1/",
        "https://2130706433/",
        "http://10.1.2.3/",
        "http://100.100.1.2/",
        "http://[::ffff:127.0.0.1]/",
        "http://[fc00::1]/",
        "http://169.254.1.2/",
        "http://[fe80::1]/",
        "http://user@example.org/",
        "http://@example.org/",
        "http://example.org:0/",
        "https://example.org\\@other.org/",
    ] {
        assert_eq!(
            parse_url(url).unwrap_err().code,
            "sniffer_blocked_url",
            "{url}"
        );
    }
    assert!(parse_url("https://[2606:4700::6810:84e5]/").is_ok());
    assert!(parse_url("https://1.1.1.1/").is_ok());
}

#[tokio::test]
async fn manual_redirect_refuses_loopback_ip() {
    let (address, task) = fixture(vec![Reply {
        status: "302 Found",
        headers: "Location: http://127.0.0.1/pvt\r\nContent-Length: 0\r\n",
        body: b"",
    }])
    .await;
    let cancel = CancelToken::new();
    let err = preview_with(&uri(address, "/redirect"), &net(address, &cancel))
        .await
        .unwrap_err();
    assert_eq!(err.code, "sniffer_blocked_url");
    assert_eq!(task.await.unwrap().len(), 1);
}

#[tokio::test]
async fn incomplete_body_and_non_media_leave_no_stage_files() {
    let (address, task) = fixture(vec![
        Reply {
            status: "200 OK",
            headers: "Content-Type: audio/mpeg\r\nContent-Length: 10\r\n",
            body: b"abc",
        },
        Reply {
            status: "200 OK",
            headers: "Content-Type: text/html\r\nContent-Length: 3\r\n",
            body: b"abc",
        },
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("output.part");
    let cancel = CancelToken::new();
    let net = net(address, &cancel);
    let failed = download_with(&[uri(address, "/incomplete")], &path, None, &net)
        .await
        .unwrap_err();
    assert_eq!(failed.code, "sniffer_network");
    let invalid = download_with(&[uri(address, "/fake.mp4")], &path, None, &net)
        .await
        .unwrap_err();
    assert_eq!(invalid.code, "sniffer_not_media");
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    task.await.unwrap();
}

#[tokio::test]
async fn preview_rejects_svg_and_image_type_spoofing() {
    let (address, task) = fixture(vec![
        Reply {
            status: "200 OK",
            headers: "Content-Type: image/svg+xml\r\nContent-Length: 0\r\n",
            body: b"",
        },
        Reply {
            status: "200 OK",
            headers: "Content-Type: image/png\r\nContent-Length: 3\r\n",
            body: b"abc",
        },
        Reply {
            status: "200 OK",
            headers: "Content-Type: image/png\r\nContent-Length: 524289\r\n",
            body: b"",
        },
    ])
    .await;
    let cancel = CancelToken::new();
    let net = net(address, &cancel);
    for code in [
        "sniffer_not_media",
        "sniffer_not_media",
        "sniffer_too_large",
    ] {
        assert_eq!(
            preview_with(&uri(address, "/image"), &net)
                .await
                .unwrap_err()
                .code,
            code
        );
    }
    task.await.unwrap();
}
