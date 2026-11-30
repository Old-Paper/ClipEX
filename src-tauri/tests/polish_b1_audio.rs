// 职责：回归验证 AI 短音效本地归类、无效音频重试及音频分类拦截。
// 输入：合成 Ogg、隔离素材库及回环 Mock 提供者。
// 输出：实际识别状态、音频切片、分类建议及请求次数断言。
#![cfg(windows)]

#[allow(dead_code)]
#[path = "support/stage5a_ai_fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/stage5a_ai_mock.rs"]
mod mock;
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;
#[allow(dead_code)]
#[path = "support/stage4a_media.rs"]
mod stage4a_media;

use clipex_lib::models::{AiQueuePhase, AiStatus, AssetAi};
use fixture::{assert_audio, config, Fixture};
use mock::{Mock, Reply};
use serde_json::json;
use stage4a_media::Tools;
use std::{
    env, fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

const QUIET: Duration = Duration::from_millis(150);
const SHORT: &str = "synthetic-short.ogg";
const LONG: &str = "synthetic-long.ogg";
const BAD: &str = "synthetic-corrupt.ogg";
const NO_AUDIO: &str = "synthetic-video-only.ogg";

fn tools_if_available() -> Option<Tools> {
    let path = env::var_os("PATH").unwrap_or_default();
    if ["ffmpeg.exe", "ffprobe.exe"].into_iter().all(|name| {
        env::split_paths(&path).any(|dir| dir.is_absolute() && dir.join(name).is_file())
    }) {
        Some(Tools::find())
    } else {
        eprintln!("Ogg integration requires FFmpeg and FFprobe on PATH; skipping real media test");
        None
    }
}

fn encode_audio(tools: &Tools, path: &Path, duration: &str) {
    tools.encode(
        path,
        &format!("sine=frequency=440:sample_rate=48000:duration={duration}"),
        &["-c:a", "libvorbis"],
    );
}

fn start(f: &Fixture, asset: &str) {
    f.service
        .recognize(asset.to_owned(), Some(f.library.root_id.clone()))
        .unwrap();
}

fn finished(f: &Fixture, asset: &str) -> AssetAi {
    let deadline = Instant::now() + Duration::from_secs(40);
    while f.service.queue_view().phase != AiQueuePhase::Idle {
        assert!(
            Instant::now() < deadline,
            "audio recognition did not finish"
        );
        thread::sleep(Duration::from_millis(25));
    }
    f.assert_no_scratch();
    f.service
        .get_asset(asset, Some(&f.library.root_id))
        .unwrap()
        .expect("audio recognition did not persist a result")
}

fn assert_short(row: &AssetAi) {
    assert!(matches!(row.status, AiStatus::Ready), "{row:?}");
    assert_eq!(row.asset_category, "音效SFX");
    assert_eq!(row.summary, "时长过短，按短音效归类");
    assert_eq!(row.error_code, None);
    assert!(!row.stale);
}

#[test]
fn short_ogg_is_ready_as_local_sfx_with_zero_provider_requests() {
    let Some(tools) = tools_if_available() else {
        return;
    };
    let mock = Mock::new(vec![]);
    let f = Fixture::new();
    let path = f.library.root.join(SHORT);
    encode_audio(&tools, &path, "0.4");
    let bytes = fs::read(&path).unwrap();
    let duration = tools.stream_property(&path, "a:0", "duration");
    assert!((0.39..=0.41).contains(&duration.parse::<f64>().unwrap()));
    assert_eq!(f.library.scan(false).indexed, 1);
    let asset = f.id(SHORT);
    f.service.save_config(config(&mock.url, None)).unwrap();

    start(&f, &asset);
    assert_short(&finished(&f, &asset));
    mock.expect_quiet(QUIET); // The mock records every request, and none are expected here.
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn invalid_and_video_only_ogg_fail_before_provider_and_allow_retry() {
    let Some(tools) = tools_if_available() else {
        return;
    };
    let mock = Mock::new(vec![]);
    let f = Fixture::new();
    let bad = f.library.root.join(BAD);
    fs::write(&bad, b"private synthetic bytes, not an Ogg stream").unwrap();
    let video_only = f.library.root.join(NO_AUDIO);
    tools.encode(
        &video_only,
        "testsrc2=size=160x90:rate=12:duration=0.4",
        &["-c:v", "libtheora", "-an", "-f", "ogg"],
    );
    assert_eq!(
        tools.stream_property(&video_only, "v:0", "codec_name"),
        "theora"
    );
    assert!(tools
        .stream_property(&video_only, "a:0", "codec_name")
        .is_empty());
    assert_eq!(f.library.scan(false).indexed, 2);
    f.service.save_config(config(&mock.url, None)).unwrap();

    for name in [BAD, NO_AUDIO] {
        let asset = f.id(name);
        start(&f, &asset);
        let row = finished(&f, &asset);
        assert!(matches!(row.status, AiStatus::Failed), "{name}: {row:?}");
        assert_eq!(row.error_code.as_deref(), Some("ai_payload_failed"));
        assert_eq!(f.service.queue_view().last_error_code, row.error_code);
        assert!(row.summary.is_empty() && row.asset_category.is_empty());
        assert!(row.moods.is_empty() && row.keywords.is_empty() && row.media_traits.is_empty());
    }

    // Repair the same indexed location in place; retry must not require clearing the failed row.
    let asset = f.id(BAD);
    let repaired = f.library.root.join("repaired-fixture.ogg");
    encode_audio(&tools, &repaired, "0.4");
    fs::copy(repaired, &bad).unwrap();
    start(&f, &asset);
    assert_short(&finished(&f, &asset));
    mock.expect_quiet(QUIET);
}

#[test]
fn longer_ogg_sends_decodable_audio_and_rejects_visual_suggestions() {
    let Some(tools) = tools_if_available() else {
        return;
    };
    let mock = Mock::new(vec![Reply::Expand(json!({
        "asset_category": "空镜视频",
        "summary": "咖啡杯画面安静。",
        "moods": ["空镜"],
        "keywords": ["咖啡杯画面"],
        "media_traits": "咖啡杯特写"
    }))]);
    let f = Fixture::new();
    let path = f.library.root.join(LONG);
    encode_audio(&tools, &path, "31");
    let bytes = fs::read(&path).unwrap();
    assert_eq!(f.library.scan(false).indexed, 1);
    let asset = f.id(LONG);
    f.service.save_config(config(&mock.url, None)).unwrap();

    start(&f, &asset);
    let request = mock.request();
    assert_eq!(request.path, "/v1/chat/completions");
    let messages = request.body["messages"].as_array().unwrap();
    let instructions = messages[0]["content"].as_str().unwrap();
    assert!(instructions.contains("音效SFX"));
    assert!(!instructions.contains("空镜视频") && !instructions.contains("平面图片"));
    let parts = messages[1]["content"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0]["type"], "text");
    assert_audio(&tools, &parts[1], &bytes);

    let row = finished(&f, &asset);
    assert!(matches!(row.status, AiStatus::Ready), "{row:?}");
    assert_eq!(row.asset_category, "音效SFX");
    assert_eq!(row.moods, ["未判断"]);
    assert!(row.keywords.is_empty());
    let result = serde_json::to_string(&row).unwrap();
    assert!(!result.contains("空镜") && !result.contains("咖啡杯"));
    mock.expect_quiet(QUIET); // Exactly one request was consumed above.
    assert_eq!(fs::read(path).unwrap(), bytes);
}
