// 职责：实测 STEP 11-A 视频分流、HTTP 安全边界和预览缓存。
// 输入：隔离生成并扫描入库的四类视频、临时应用目录及本机回环。
// 输出：真实 206、WebM 容器、像素格式、持久探测及淘汰回归断言。
#[path = "support/stage4a_cache.rs"]
mod cache;
#[path = "support/stage4a_media.rs"]
mod fixtures;
#[path = "support/stage4a_stress.rs"]
mod stress;
#[path = "support/stage4a_transport.rs"]
mod transport;

use clipex_lib::media::video_contract::{PlaybackRoute, PreviewMode};
use fixtures::{Library, DIRECT, HEVC, PRORES, REMUX};
use reqwest::{header, StatusCode, Url};
use std::{fs, path::PathBuf, sync::Mutex};
use transport::{cache_entries, Playback};

// The service's worker counts cover the entire test process, not just an engine.
static PLAYBACK_TESTS: Mutex<()> = Mutex::new(());

#[tokio::test]
async fn real_video_matrix_routes_and_serves_valid_media() {
    let _serial = PLAYBACK_TESTS.lock().unwrap();
    let lib = Library::new(&[DIRECT, REMUX, PRORES, HEVC]);
    let playback = Playback::new(&lib).await;
    let direct = playback.begin(DIRECT, PreviewMode::Quicklook, 1).await;
    assert_eq!(direct.route, PlaybackRoute::Direct);
    assert!(direct.url.is_empty());
    assert_eq!(
        PathBuf::from(direct.native_path.unwrap())
            .canonicalize()
            .unwrap(),
        lib.root.join(DIRECT).canonicalize().unwrap()
    );
    assert!(cache_entries(&lib.state.data_dir, "mp4").is_empty());

    let remux = playback.begin(REMUX, PreviewMode::Quicklook, 2).await;
    assert_eq!(remux.route, PlaybackRoute::RemuxCache);
    assert!(remux.native_path.is_none());
    let url = Url::parse(&remux.url).unwrap();
    assert_eq!(url.scheme(), "http");
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let range = playback
        .client
        .get(url.clone())
        .header(header::RANGE, "bytes=0-1023")
        .send()
        .await
        .unwrap();
    assert_eq!(range.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(range.headers()[header::CONTENT_TYPE], "video/mp4");
    assert!(!range
        .headers()
        .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    for (origin, allowed) in [
        ("http://tauri.localhost", true),
        ("https://evil.invalid", false),
    ] {
        let cors_range = playback
            .client
            .get(url.clone())
            .header(header::ORIGIN, origin)
            .header(header::RANGE, "bytes=0-9")
            .send()
            .await
            .unwrap();
        assert_eq!(cors_range.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(cors_range.headers()[header::VARY], "Origin");
        assert_eq!(
            cors_range
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .map(|value| value.to_str().unwrap()),
            allowed.then_some(origin)
        );
    }
    let paths = cache_entries(&lib.state.data_dir, "mp4");
    assert_eq!(paths.len(), 1, "a remux publishes exactly one sharded MP4");
    let proxy = fs::read(&paths[0]).unwrap();
    #[cfg(windows)]
    transport::assert_faststart(&proxy);
    assert_eq!(
        range.headers()[header::CONTENT_RANGE],
        format!("bytes 0-1023/{}", proxy.len())
    );
    let head = playback
        .client
        .head(url.clone())
        .header(header::RANGE, "bytes=0-1023")
        .send()
        .await
        .unwrap();
    assert_eq!(head.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        head.headers()[header::CONTENT_RANGE],
        range.headers()[header::CONTENT_RANGE]
    );
    assert_eq!(head.headers()[header::CONTENT_LENGTH], "1024");
    assert!(head.bytes().await.unwrap().is_empty());
    let bytes = range.bytes().await.unwrap();
    assert_eq!(bytes.as_ref(), &proxy[..1024]);
    assert_eq!(&bytes[4..8], b"ftyp");
    assert_eq!(
        lib.tools.stream_property(&paths[0], "v:0", "codec_name"),
        "h264"
    );
    assert_eq!(
        lib.tools.stream_property(&paths[0], "a:0", "codec_name"),
        "aac"
    );
    let invalid_range = playback
        .client
        .get(url.clone())
        .header(header::RANGE, "bytes=0-1,3-4")
        .send()
        .await
        .unwrap();
    assert_eq!(invalid_range.status(), StatusCode::RANGE_NOT_SATISFIABLE);

    let token = url
        .query_pairs()
        .find(|(key, _)| key == "token")
        .unwrap()
        .1
        .into_owned();
    // Change a valid Base64URL symbol, not just the token length or structure.
    let replacement = if token.starts_with('A') { "B" } else { "A" };
    let wrong_token = format!("{replacement}{}", &token[1..]);
    for (field, value, status) in [
        ("token", wrong_token, StatusCode::FORBIDDEN),
        ("asset_id", "not-a-uuid".to_owned(), StatusCode::NOT_FOUND),
    ] {
        let bad = playback
            .client
            .get(replace_param(&url, field, &value))
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), status, "altered {field}");
    }
    let other_id = lib.id(DIRECT).to_string();
    let wrong_asset = playback
        .client
        .get(replace_param(&url, "asset_id", &other_id))
        .send()
        .await
        .unwrap();
    assert_eq!(
        wrong_asset.status(),
        StatusCode::FORBIDDEN,
        "the active session does not authorize a different indexed asset"
    );

    for (epoch, name) in [(3, PRORES), (4, HEVC)] {
        let session = playback.begin(name, PreviewMode::Quicklook, epoch).await;
        assert_eq!(session.route, PlaybackRoute::LiveStream, "{name}");
        assert!(session.native_path.is_none());
        let response = playback
            .client
            .get(&session.url)
            .header(header::RANGE, "bytes=0-")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{name}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], "video/webm");
        assert_eq!(response.headers()[header::TRANSFER_ENCODING], "chunked");
        let bytes = response.bytes().await.unwrap();
        assert!(bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]));
        if name == HEVC {
            let original = lib.root.join(HEVC);
            assert_eq!(
                lib.tools.stream_property(&original, "v:0", "codec_name"),
                "hevc"
            );
            assert_eq!(
                lib.tools.stream_property(&original, "v:0", "pix_fmt"),
                "yuv422p10le"
            );
            let output = lib.state.data_dir.join("captured.webm");
            fs::write(&output, bytes).unwrap();
            assert_eq!(
                lib.tools.stream_property(&output, "v:0", "codec_name"),
                "vp8"
            );
            assert_eq!(
                lib.tools.stream_property(&output, "v:0", "pix_fmt"),
                "yuv420p"
            );
        }
    }
    assert_eq!(
        cache_entries(&lib.state.data_dir, "mp4"),
        paths,
        "live output is not cached"
    );
    let stale = playback.client.get(url).send().await.unwrap();
    assert_eq!(stale.status(), StatusCode::GONE);
    playback.engine.clear();
}

fn replace_param(url: &Url, name: &str, value: &str) -> Url {
    let mut changed = url.clone();
    changed
        .query_pairs_mut()
        .clear()
        .extend_pairs(url.query_pairs().map(|(key, existing)| {
            let changed = if key == name {
                value.to_owned()
            } else {
                existing.into_owned()
            };
            (key, changed)
        }));
    changed
}
