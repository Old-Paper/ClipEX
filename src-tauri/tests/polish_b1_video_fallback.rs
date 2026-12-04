// 职责：回归静图视频、纯音轨/封面容器与结构化预览错误。
// 输入：本机 FFmpeg/FFprobe 动态合成的媒体和隔离回环预览服务。
// 输出：播放决策、真实 HTTP 转码/转封装、可解码帧和中文错误断言。
#[path = "support/b1_video_fixtures.rs"]
mod fixtures;
#[allow(dead_code)] // The existing media support also contains unrelated scanner fixtures.
#[path = "support/stage4a_media.rs"]
mod stage4a_media;

use base64::{engine::general_purpose::STANDARD, Engine};
use clipex_lib::{
    cancel::CancelToken,
    media::{
        proxy_cache::ProxyCache,
        transcode::plan,
        video_contract::{PlaybackRoute, PreviewMode, VideoPreviewSession},
        video_error::inspect_source,
    },
};
use fixtures::{decoded_frames, directory, inspect, Playback, COVER, DIRECT, ODD};
use stage4a_media::Tools;
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

// The worker slot is global within this integration-test executable.
static WORKER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn odd_single_frame_with_sound_is_transcoded_to_playable_even_webm() {
    let _worker = WORKER.lock().await;
    let (_temp, root) = directory();
    let tools = Tools::find();
    fixtures::odd(&tools, &root);
    let playback = Playback::new(&tools, &root, &[ODD]).await;
    let original = root.join(ODD);
    let (mut probe, size) = inspect(&playback.cache, &original);
    assert!(!probe.audio_only);
    assert_eq!((probe.width, probe.height), (321, 241));
    assert_eq!(probe.pixel_format.as_deref(), Some("yuv444p"));
    assert_eq!(probe.duration_ms, Some(1000));
    assert_eq!(decoded_frames(&tools, &original, "v:0"), 1);
    assert!(decoded_frames(&tools, &original, "a:0") > 0);

    let decision = plan(&probe, size, PreviewMode::Quicklook);
    assert_eq!(decision.route, PlaybackRoute::LiveStream);
    let args: Vec<_> = decision
        .args
        .iter()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert!(args.contains(&"-vf"));
    assert!(args
        .iter()
        .any(|arg| arg.contains("scale=trunc(iw/2)*2:trunc(ih/2)*2")));
    for pair in [
        ["-c:v", "libvpx"],
        ["-pix_fmt", "yuv420p"],
        ["-c:a", "libopus"],
    ] {
        assert!(
            args.windows(2).any(|window| window == pair.as_slice()),
            "{args:?}"
        );
    }
    probe.audio_codec = None;
    probe.audio_stream_index = None;
    let silent = plan(&probe, size, PreviewMode::Quicklook);
    assert!(silent.args.iter().all(|arg| arg.to_str() != Some("-c:a")));

    let session = playback.begin(ODD, 1).await;
    assert_eq!(session.route, PlaybackRoute::LiveStream);
    assert!(session.native_path.is_none());
    assert!(!session.audio_only);
    assert!(session.cover_data_url.is_none());
    let error = session
        .transcode_error
        .as_ref()
        .expect("missing live error descriptor");
    assert_eq!(error.code, "video_transcode_failed");
    assert_eq!(error.message, "预览转码失败（编码：h264/yuv444p）");
    let captured = root.join("captured.webm");
    playback.download(&session, "video/webm", &captured).await;
    assert_eq!(tools.stream_property(&captured, "v:0", "codec_name"), "vp8");
    assert_eq!(
        tools.stream_property(&captured, "v:0", "pix_fmt"),
        "yuv420p"
    );
    assert_eq!(tools.stream_property(&captured, "v:0", "width"), "320");
    assert_eq!(tools.stream_property(&captured, "v:0", "height"), "240");
    assert_eq!(
        tools.stream_property(&captured, "a:0", "codec_name"),
        "opus"
    );
    assert!(decoded_frames(&tools, &captured, "v:0") > 0);
    assert!(decoded_frames(&tools, &captured, "a:0") > 0);

    let seek = playback.begin_at(ODD, 2, 0.9).await;
    assert_eq!(seek.start_sec, 0.0);
    playback.download(&seek, "video/webm", &captured).await;
    assert!(decoded_frames(&tools, &captured, "v:0") > 0);
    playback.engine.clear();
}

#[tokio::test]
async fn regular_single_frame_mp4_stays_native_unless_webview_requests_transcode() {
    let _worker = WORKER.lock().await;
    let (_temp, root) = directory();
    let tools = Tools::find();
    fixtures::direct(&tools, &root);
    let playback = Playback::new(&tools, &root, &[DIRECT]).await;
    let original = root.join(DIRECT);
    assert_eq!(decoded_frames(&tools, &original, "v:0"), 1);
    let (probe, size) = inspect(&playback.cache, &original);
    assert!(!probe.audio_only);
    assert_eq!(probe.cover_stream_index, None);
    assert_eq!(probe.duration_ms, Some(1000));
    assert_eq!(
        plan(&probe, size, PreviewMode::Quicklook).route,
        PlaybackRoute::Direct
    );
    let session = playback.begin(DIRECT, 1).await;
    assert!(!session.audio_only);
    assert_eq!(session.duration_ms, 1000.0);
    assert_native(&session, &original);
    let retry = playback.session(DIRECT, 2, 0.0, true).await;
    assert_eq!(retry.route, PlaybackRoute::LiveStream);
    let fallback = root.join("forced.webm");
    playback.download(&retry, "video/webm", &fallback).await;
    assert_eq!(tools.stream_property(&fallback, "v:0", "codec_name"), "vp8");
    assert_eq!(decoded_frames(&tools, &fallback, "v:0"), 1);
    playback.engine.clear();
}

#[tokio::test]
async fn audio_only_mp4_webm_mkv_mov_fall_back_to_playable_audio() {
    let _worker = WORKER.lock().await;
    let (_temp, root) = directory();
    let tools = Tools::find();
    let matrix = [
        ("only.mp4", "aac", "aac", true),
        ("only.webm", "libopus", "opus", true),
        ("only.mkv", "flac", "flac", false),
        ("only.mov", "pcm_s16le", "pcm_s16le", false),
    ];
    for (name, encoder, _, _) in matrix {
        fixtures::audio(&tools, &root, name, encoder);
    }
    let names: Vec<_> = matrix.iter().map(|(name, ..)| *name).collect();
    let playback = Playback::new(&tools, &root, &names).await;
    for (index, (name, _, source_codec, native)) in matrix.into_iter().enumerate() {
        let original = root.join(name);
        let (probe, _) = inspect(&playback.cache, &original);
        assert!(probe.audio_only, "{name}");
        assert_eq!(probe.cover_stream_index, None, "{name}");
        assert_eq!(probe.audio_codec.as_deref(), Some(source_codec), "{name}");
        let session = playback.begin(name, (index + 1) as u64).await;
        assert!(session.audio_only, "{name}");
        assert!(session.cover_data_url.is_none(), "{name}");
        let output = if native {
            assert_native(&session, &original);
            original
        } else {
            assert_eq!(session.route, PlaybackRoute::RemuxCache, "{name}");
            assert!(session.native_path.is_none(), "{name}");
            assert!(session.transcode_error.is_none(), "{name}");
            let output = root.join(format!("captured-{index}.mp4"));
            playback.download(&session, "audio/mp4", &output).await;
            output
        };
        assert_eq!(decoded_frames(&tools, &output, "v:0"), 0, "{name}");
        assert!(decoded_frames(&tools, &output, "a:0") > 0, "{name}");
        let expected_codec = if native { source_codec } else { "aac" };
        assert_eq!(
            tools.stream_property(&output, "a:0", "codec_name"),
            expected_codec,
            "{name}"
        );
    }
    playback.engine.clear();
}

#[tokio::test]
async fn attached_picture_supplies_real_cover_bytes_and_playable_audio() {
    let _worker = WORKER.lock().await;
    let (_temp, root) = directory();
    let tools = Tools::find();
    fixtures::cover(&tools, &root);
    let original = root.join(COVER);
    let playback = Playback::new(&tools, &root, &[COVER]).await;
    let (probe, _) = inspect(&playback.cache, &original);
    assert!(probe.audio_only);
    assert!(probe.cover_stream_index.is_some());
    assert_ne!(probe.cover_stream_index, probe.audio_stream_index);
    assert_eq!(probe.audio_codec.as_deref(), Some("aac"));
    let session = playback.begin(COVER, 1).await;
    assert!(session.audio_only);
    assert_native(&session, &original);
    assert!(decoded_frames(&tools, &original, "a:0") > 0);
    let data_url = session
        .cover_data_url
        .as_deref()
        .expect("missing attached cover");
    let (prefix, encoded) = data_url.split_once(',').unwrap();
    let bytes = STANDARD.decode(encoded).unwrap();
    let format = image::guess_format(&bytes).unwrap();
    assert_eq!(prefix, format!("data:{};base64", format.to_mime_type()));
    let pixels = image::load_from_memory_with_format(&bytes, format)
        .unwrap()
        .to_rgb8();
    assert!(pixels.width() > 0 && pixels.height() > 0);
    let [red, green, blue] = pixels.get_pixel(pixels.width() / 2, pixels.height() / 2).0;
    assert!(
        red > 200 && green < 40 && blue < 40,
        "not the real red cover: {red} {green} {blue}"
    );
}

#[test]
fn unreadable_media_distinguishes_damaged_and_missing_with_localized_errors() {
    let (_temp, root) = directory();
    let tools = Tools::find();
    fixtures::direct(&tools, &root);
    fs::write(root.join("empty.mp4"), []).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(root.join(DIRECT))
        .unwrap()
        .set_len(8)
        .unwrap();
    let cache = ProxyCache::new(&root).unwrap();
    let damaged = "文件已损坏或为空（0 B），无法预览";
    for (name, code, message) in [
        ("empty.mp4", "video_source_damaged", damaged),
        (
            DIRECT,
            "video_probe_failed",
            "媒体探测失败：编码不受支持或文件损坏",
        ),
        (
            "missing.mp4",
            "video_source_missing",
            "原文件不存在或已被移动",
        ),
    ] {
        let error = inspect_source(
            &cache,
            Uuid::new_v4(),
            &root.join(name),
            None,
            &CancelToken::new(),
        )
        .unwrap_err();
        assert_eq!(error.code, code, "{name}");
        assert_eq!(error.message, message, "{name}");
    }
}

fn assert_native(session: &VideoPreviewSession, original: &Path) {
    assert_eq!(session.route, PlaybackRoute::Direct);
    assert!(session.url.is_empty());
    assert!(session.transcode_error.is_none());
    let path = PathBuf::from(session.native_path.as_deref().expect("missing native path"));
    assert_eq!(
        path.canonicalize().unwrap(),
        original.canonicalize().unwrap()
    );
}
