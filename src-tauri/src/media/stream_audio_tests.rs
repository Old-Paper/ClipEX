// 职责：回归缓存预算不足时的纯音轨实时代理。
// 输入：一秒合成 PCM MOV、仅能容纳探测结果的小缓存及本机 FFmpeg。
// 输出：试听起点、错误描述、HTTP 媒体类型及可解码 AAC 断言。
use std::{fs, process::Command, time::Duration};

use crate::media::{probe::MediaTools, video_contract::{VideoPreviewRequest, PreviewMode, PlaybackRoute}};
use crate::media::transcode::select_route;
use crate::media::video_error::inspect_source;

use super::*;

#[tokio::test]
async fn audio_proxy_over_budget_uses_live_aac_at_requested_time() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("tone.mov");
    let cancel = CancelToken::new();
    let ffmpeg = MediaTools::discover_ffmpeg(None, &cancel).expect("requires FFmpeg on PATH");
    let encoded = Command::new(&ffmpeg)
        .env_remove("FFREPORT")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=880:sample_rate=48000:duration=1",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(encoded.status.success(), "{:?}", encoded.stderr);
    let original = fs::read(&path).unwrap();
    let asset = Uuid::new_v4();
    let cache = Arc::new(ProxyCache::with_budget(&root, 4096).unwrap());
    let (probe, stamp) = inspect_source(&cache, asset, &path, None, &cancel).unwrap();
    assert!(probe.audio_only);
    assert_eq!(
        select_route(&probe, stamp.file_size),
        PlaybackRoute::RemuxCache
    );
    let resolved = path.clone();
    let engine = PreviewEngine::start(
        cache,
        Arc::new(move |id| (id == asset).then(|| resolved.clone())),
    )
    .await
    .unwrap();
    engine.advance(1).unwrap();
    let session = engine
        .authorize(
            VideoPreviewRequest {
                asset_id: asset.to_string(),
            force_transcode: false,
                mode: PreviewMode::Quicklook,
                start_sec: 0.5,
                epoch: 1,
            },
            path.clone(),
            probe,
            stamp,
            Some(ffmpeg.clone()),
        )
        .await
        .unwrap();
    assert_eq!(session.route, PlaybackRoute::LiveStream);
    assert_eq!(session.start_sec, 0.5);
    assert!(session.audio_only);
    assert_eq!(
        session.transcode_error.unwrap().code,
        "video_transcode_failed"
    );

    let client = reqwest::Client::builder()
        .http1_only()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();
    let head = client.head(&session.url).send().await.unwrap();
    assert_eq!(head.status(), reqwest::StatusCode::OK);
    assert_eq!(head.headers()["content-type"], "audio/mp4");
    assert_eq!(head.headers()["accept-ranges"], "none");
    let response = client.get(&session.url).send().await.unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "audio/mp4");
    let bytes = response.bytes().await.unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");
    assert!(bytes.windows(4).any(|atom| atom == b"moof"));
    let captured = root.join("captured.mp4");
    fs::write(&captured, bytes).unwrap();
    let decoded = Command::new(ffmpeg)
        .env_remove("FFREPORT")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(&captured)
        .args([
            "-map",
            "0:a:0",
            "-c:a",
            "pcm_s16le",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(decoded.status.success(), "{:?}", decoded.stderr);
    // 0.500 s of stereo 48 kHz s16le plus at most a few AAC packets of padding.
    assert!((96_000..107_000).contains(&decoded.stdout.len()));
    assert_eq!(fs::read(path).unwrap(), original);
    engine.clear();
}
