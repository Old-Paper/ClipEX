// 职责：用实际工具验证超长 Windows 原件路径、缓存键与回环实时流。
// 输入：隔离临时目录、可选指定目录内的 FFmpeg/FFprobe（不得回退到 PATH）。
// 输出：真实 WebP 缩略图/波形、FFV1 10-bit → VP8/Opus WebM 及原件不变断言。
use crate::cancel::CancelToken;
use crate::media::{
    probe::{probe, MediaTools},
    proxy_cache::ProxyCache,
    stream_server::PreviewEngine,
    video_contract::{PlaybackRoute, PreviewMode, VideoPreviewRequest},
    video_error::inspect_with_tool,
};
use crate::models::{MediaType, ThumbStatus};
use std::{ffi::OsStr, fs, path::Path, process::Command, sync::Arc, time::Duration};
use uuid::Uuid;

#[tokio::test]
async fn long_unicode_originals_keep_cache_identity_and_decode_real_live_webm() {
    let cancel = CancelToken::new();
    let tools = match std::env::var_os("CLIPEX_TEST_MEDIA_BIN") {
        Some(dir) => MediaTools::discover_with_path(Some(Path::new(&dir)), OsStr::new(""), &cancel),
        None => MediaTools::discover(None, &cancel),
    };
    let encoder = tools
        .ffmpeg
        .as_ref()
        .expect("requires a working FFmpeg with fd input");
    let inspector = tools
        .ffprobe
        .as_ref()
        .expect("requires a working FFprobe with fd input");
    let temp = tempfile::Builder::new()
        .prefix("clipex-long-media-")
        .tempdir()
        .unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base
        .join("深层库 有空格")
        .join("a.段落-".repeat(12))
        .join("b.机位-".repeat(12));
    fs::create_dir_all(&root).unwrap();
    let stem = format!("镜头 音轨-{}", "Take 50% #01.A-".repeat(10));
    let video = root.join(format!("{stem}.mkv"));
    let audio = root.join(format!("{stem}.wav"));
    assert!(stem.encode_utf16().count() >= 135);
    assert!(video.to_string_lossy().encode_utf16().count() > 260);
    // Fixture synthesis is not a capability required of the shipped decoder.
    let generator = std::env::var_os("CLIPEX_TEST_FIXTURE_FFMPEG")
        .unwrap_or_else(|| encoder.as_os_str().to_owned());
    let generate = |path: &Path, args: &[&str]| {
        let result = Command::new(&generator)
            .env_remove("FFREPORT")
            .args(["-nostdin", "-v", "error"])
            .args(args)
            .arg(path)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    generate(
        &video,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=10:duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=1",
            "-c:v",
            "ffv1",
            "-pix_fmt",
            "yuv422p10le",
            "-c:a",
            "pcm_s16le",
        ],
    );
    generate(
        &audio,
        &["-f", "lavfi", "-i", "sine=duration=1", "-c:a", "pcm_s24le"],
    );
    let originals = [fs::read(&video).unwrap(), fs::read(&audio).unwrap()];
    let asset = Uuid::new_v4();
    for (path, kind, ext, id) in [
        (&video, MediaType::Video, "mkv", asset),
        (&audio, MediaType::Audio, "wav", Uuid::new_v4()),
    ] {
        let thumbs = base.join("thumbs");
        let result = probe(path, &id.to_string(), &thumbs, kind, ext, &tools, &cancel);
        assert_eq!(result.thumb_status, ThumbStatus::Ready);
        let key = result.thumb_rel_path.unwrap();
        assert_eq!(key, format!("{}/{id}.webp", &id.to_string()[..2]));
        let pixels = image::open(thumbs.join(key)).unwrap();
        assert!(pixels.width() > 0 && pixels.height() > 0);
        assert_eq!(result.duration_ms, Some(1000));
    }
    let cache = Arc::new(ProxyCache::new(&base).unwrap());
    let (probe, stamp) =
        inspect_with_tool(&cache, asset, &video, Some(inspector), &cancel).unwrap();
    assert_eq!(probe.pixel_format.as_deref(), Some("yuv422p10le"));
    let source = video.clone();
    let engine = PreviewEngine::start(
        cache,
        Arc::new(move |id| (id == asset).then(|| source.clone())),
    )
    .await
    .unwrap();
    engine.advance(1).unwrap();
    let session = engine
        .authorize(
            VideoPreviewRequest {
                asset_id: asset.to_string(),
                mode: PreviewMode::Quicklook,
                epoch: 1,
                start_sec: 0.0,
                force_transcode: false,
            },
            video.clone(),
            probe,
            stamp,
            Some(encoder.clone()),
        )
        .await
        .unwrap();
    assert_eq!(session.route, PlaybackRoute::LiveStream);
    assert!(!session.url.contains("50%"));
    let response = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap()
        .get(session.url)
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    assert_eq!(response.headers()["content-type"], "video/webm");
    let output = base.join("result.webm");
    fs::write(&output, response.bytes().await.unwrap()).unwrap();
    let report = Command::new(inspector)
        .env_remove("FFREPORT")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-show_entries",
            "stream=codec_name,nb_read_frames",
            "-of",
            "json",
            "-i",
        ])
        .arg(output)
        .output()
        .unwrap();
    assert!(report.status.success());
    let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    for (i, codec) in ["vp8", "opus"].iter().enumerate() {
        assert_eq!(report["streams"][i]["codec_name"].as_str(), Some(*codec));
        assert!(
            report["streams"][i]["nb_read_frames"]
                .as_str()
                .unwrap()
                .parse::<u32>()
                .unwrap()
                > 0
        );
    }
    engine.clear();
    assert_eq!(
        originals,
        [fs::read(video).unwrap(), fs::read(audio).unwrap()]
    );
}
