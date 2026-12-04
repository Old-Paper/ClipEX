// 职责：用注入 DNS 钉住地址的回环夹具回归素材传输和预览。
// 输入：本地合成 HTTP 响应、伪造媒体及非公开地址。
// 输出：回退、头部、拒绝条件和失败后暂存清理断言。
use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::*;

const MP3: [u8; 834] = {
    let mut bytes = [0; 834];
    bytes[0] = 0xff;
    bytes[1] = 0xfb;
    bytes[2] = 0x90;
    bytes[417] = 0xff;
    bytes[418] = 0xfb;
    bytes[419] = 0x90;
    bytes
};

pub(super) struct Reply {
    pub(super) status: &'static str,
    pub(super) headers: &'static str,
    pub(super) body: &'static [u8],
}

pub(super) async fn fixture(replies: Vec<Reply>) -> (SocketAddr, JoinHandle<Vec<String>>) {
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

pub(super) fn net(address: SocketAddr, cancel: &CancelToken) -> Net<'_> {
    let mut net = Net::new(
        &uri(address, "/article?secret=1#private"),
        cancel,
        Duration::from_secs(5),
    );
    net.fixture = Some(address);
    net
}

// A direct-file job must succeed without consulting even an unavailable engine.
pub(super) fn unavailable_engine(data: &Path) -> Arc<MediaEngine> {
    std::fs::write(data.join("media-engine.json"), b"invalid config").unwrap();
    Arc::new(MediaEngine::open(data, None))
}

pub(super) fn uri(address: SocketAddr, path: &str) -> String {
    format!("http://fixture.test:{}{path}", address.port())
}

#[tokio::test]
async fn forbidden_and_missing_fall_back_and_use_response_mime() {
    let bytes = &MP3;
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
            headers: "Content-Type: Audio/MPEG; x=1\r\nContent-Length: 834\r\n",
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
    let result = download_with(
        &candidates,
        &file,
        &unavailable_engine(dir.path()),
        &net(address, &cancel),
        Policy::default(),
    )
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

#[tokio::test]
async fn manual_redirect_keeps_query_and_reports_terminal_status() {
    let (address, task) = fixture(vec![
        Reply {
            status: "302 Found",
            headers: "Location: /missing.mp3?download=1\r\nContent-Length: 0\r\n",
            body: b"",
        },
        Reply {
            status: "404 Not Found",
            headers: "Content-Length: 0\r\n",
            body: b"",
        },
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("output.part");
    let cancel = CancelToken::new();
    let failure = download_with(
        &[uri(address, "/download")],
        &path,
        &unavailable_engine(dir.path()),
        &net(address, &cancel),
        Policy::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(failure.code, "sniffer_unavailable");
    assert_eq!(failure.message, "素材服务器返回 HTTP 404");
    assert!(!path.exists());
    assert!(task.await.unwrap()[1].starts_with("get /missing.mp3?download=1 http/1.1"));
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
            headers: "Content-Type: video/mp4\r\nContent-Length: 3\r\n",
            body: b"<h>",
        },
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("output.part");
    let cancel = CancelToken::new();
    let net = net(address, &cancel);
    let private = tempfile::tempdir().unwrap();
    let engine = unavailable_engine(private.path());
    let failed = download_with(
        &[uri(address, "/incomplete")],
        &path,
        &engine,
        &net,
        Policy::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(failed.code, "sniffer_network");
    let invalid = download_with(
        &[uri(address, "/fake.mp4"), uri(address, "/do-not-fetch")],
        &path,
        &engine,
        &net,
        Policy::default(),
    )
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
