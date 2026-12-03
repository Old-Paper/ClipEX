// 职责：实际转封装离线合成 VOD 并回归子资源拒绝与清理。
// 输入：只允许测试专用回环路由的 HTTP 夹具和本机 FFmpeg。
// 输出：最高变体、MP4 结构、预算拒绝和暂存清理断言。
use crate::{cancel::CancelToken, media::probe::MediaTools, models::MediaType};

use super::super::{download_with, tests::{fixture, net, uri, Reply}, Policy};
use super::*;

const MASTER: &[u8] = b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=10\n/unused.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=10000\n/high.m3u8\n";
const VOD: &[u8] = b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:1,\n/segment.ts\n#EXT-X-ENDLIST\n";

fn playlist(body: &'static [u8]) -> Reply {
    Reply { status: "200 OK", headers: "Content-Type: application/vnd.apple.mpegurl\r\n", body }
}

#[tokio::test]
async fn offline_hls_selects_highest_and_remuxes_only_local_files() {
    let cancel = CancelToken::new();
    let Some(ffmpeg) = MediaTools::discover_ffmpeg(None, &cancel) else {
        panic!("offline HLS success gate requires a working local FFmpeg");
    };
    let dir = tempfile::tempdir().unwrap();
    let segment = dir.path().join("generated.ts");
    let output = std::process::Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=c=blue:s=32x32:r=12:d=1",
               "-c:v", "mpeg2video", "-f", "mpegts"])
        .arg(&segment).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let bytes = std::fs::read(segment).unwrap().into_boxed_slice();
    let (addr, requests) = fixture(vec![playlist(MASTER), playlist(VOD), Reply {
        status: "200 OK", headers: "Content-Type: video/mp2t\r\n", body: Box::leak(bytes),
    }]).await;
    let path = dir.path().join("output.part");
    let got = download_with(&[uri(addr, "/master.m3u8")], &path, None, &net(addr, &cancel), Policy::default())
        .await.unwrap();
    assert_eq!((got.extension, got.media_type), (".mp4", MediaType::Video));
    let requests = requests.await.unwrap();
    assert!(requests[1].starts_with("get /high.m3u8 "));
    assert!(requests[2].starts_with("get /segment.ts "));
    assert_eq!(dir.path().read_dir().unwrap().count(), 2);
}

#[tokio::test]
async fn hls_materialization_rejects_private_resources_and_strict_byte_budget() {
    let (addr, requests) = fixture(vec![Reply {
        status: "200 OK", headers: "Content-Type: video/mp2t\r\nContent-Length: 9\r\n", body: b"123456789",
    }]).await;
    let cancel = CancelToken::new();
    let net = net(addr, &cancel);
    let base = Url::parse(&uri(addr, "/high.m3u8")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut local = Local { path: dir.path(), base: &base, net: &net, remaining: 8, fetched: HashMap::new() };
    for resource in [Resource::Segment, Resource::Key, Resource::Init] {
        let failure = local.fetch(resource, "http://127.0.0.1/non-public", false, false).await.unwrap_err();
        assert_eq!(failure.code, "sniffer_blocked_url");
    }
    let failure = local.fetch(Resource::Segment, "/segment.ts", false, false).await.unwrap_err();
    assert_eq!(failure.code, "sniffer_too_large");
    assert_eq!(requests.await.unwrap().len(), 1);
    let base_path = dir.path().to_owned();
    drop(dir);
    assert!(!base_path.exists());
}
