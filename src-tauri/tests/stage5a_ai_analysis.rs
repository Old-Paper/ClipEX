// 职责：验证显式 AI 连接、密钥隔离和独立素材洞察的完整离线流程。
// 输入：回环 Mock、合成 PNG／MP4／WAV、临时 SQLite 和 Windows DPAPI。
// 输出：请求签名、上传边界、中文搜索与非破坏性更新断言。
#![cfg(windows)]

#[path = "support/stage5a_ai_fixture.rs"]
mod fixture;
#[path = "support/stage5a_ai_migration.rs"]
mod migration;
#[path = "support/stage5a_ai_mock.rs"]
mod mock;
#[path = "support/stage5a_ai_queue.rs"]
mod queue;
#[path = "support/stage1.rs"]
mod stage1;
#[allow(dead_code)]
#[path = "support/stage4a_media.rs"]
mod stage4a_media;

use clipex_lib::{
    ai::AiService,
    bootstrap::DB_FILE_NAME,
    db::connection::open_reader,
    models::{AiProviderKind, AiQueuePhase, AssetCardQuery},
};
use fixture::{
    assert_audio, assert_image, assert_video, config, Fixture, AUDIO, IMAGE, KEY, NOTE, VIDEO,
};
use mock::{Mock, Reply, Request};
use serde_json::Value;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

const CHAT: &str = "/v1/chat/completions";
const QUIET: Duration = Duration::from_millis(650);

fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "AI workflow did not reach expected state"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

fn wait_idle(service: &AiService) {
    wait_until(|| service.queue_view().phase == AiQueuePhase::Idle);
}

fn note_ids(f: &Fixture, term: &str) -> Vec<String> {
    f.library
        .state
        .db
        .list_asset_cards(AssetCardQuery {
            root_id: Some(f.library.root_id.clone()),
            search_text: Some(term.into()),
            limit: 10,
            ..Default::default()
        })
        .unwrap()
        .items
        .into_iter()
        .map(|row| row.asset_id)
        .collect()
}

fn media(request: &Request) -> &[Value] {
    assert_eq!(request.path, CHAT);
    assert_eq!(request.body["model"], "fixture-model");
    let messages = request.body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    let contents = messages[1]["content"].as_array().unwrap();
    assert_eq!(contents[0]["type"], "text");
    let body = request.body.to_string();
    for secret in [KEY, NOTE, IMAGE, VIDEO, AUDIO] {
        assert!(!body.contains(secret), "request exposed private metadata");
    }
    &contents[1..]
}

fn ai_ids(f: &Fixture, term: &str) -> Vec<String> {
    let conn = open_reader(&f.library.state.data_dir.join(DB_FILE_NAME)).unwrap();
    let mut stmt = conn
        .prepare("SELECT asset_id FROM asset_ai_fts WHERE asset_ai_fts MATCH ?1")
        .unwrap();
    stmt.query_map([format!("\"{term}\"")], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn dpapi_key_survives_reopen_without_raw_view_or_config_and_rejects_unsafe_endpoints() {
    let mock = Mock::new(vec![Reply::Probe, Reply::Probe]);
    let f = Fixture::new();
    let dir = &f.library.state.data_dir;
    assert!(!f.service.config_view().unwrap().enabled);
    assert_eq!(
        tauri::async_runtime::block_on(f.service.probe())
            .err()
            .unwrap()
            .code,
        "ai_disabled"
    );
    assert!(!dir.join("ai-config.json").exists());
    mock.expect_quiet(Duration::from_millis(100));

    let view = f.service.save_config(config(&mock.url, Some(KEY))).unwrap();
    assert!(view.has_api_key);
    assert_eq!(view.api_key_tail.as_deref(), Some("****87QX"));
    assert!(!serde_json::to_string(&view).unwrap().contains(KEY));
    let config_path = dir.join("ai-config.json");
    let secret_path = dir.join("ai_provider_key.dpapi");
    let saved = fs::read(&config_path).unwrap();
    let blob = fs::read(&secret_path).unwrap();
    assert!(blob.len() > KEY.len());
    for bytes in [&saved, &blob] {
        assert!(!bytes
            .windows(KEY.len())
            .any(|window| window == KEY.as_bytes()));
    }
    assert!(!String::from_utf8(saved.clone())
        .unwrap()
        .contains("api_key"));
    for invalid in [
        "http://192.0.2.1:8888/v1",
        "http://127.1:8888/v1",
        "http://127.0.0.1.invalid:8888",
        "http://user:synthetic-password@127.0.0.1:8888",
        "http://127.0.0.1:8888/v1?key=synthetic-query",
        "http://127.0.0.1:8888/v1#synthetic-fragment",
        "http://0.0.0.0:8888",
    ] {
        let error = f
            .service
            .save_config(config(invalid, Some("not-stored")))
            .err()
            .unwrap();
        assert_eq!(
            error.code, "ai_endpoint_invalid",
            "accepted or misclassified {invalid}"
        );
        assert!(!serde_json::to_string(&error)
            .unwrap()
            .contains("synthetic-"));
        assert_eq!(fs::read(&config_path).unwrap(), saved);
        assert_eq!(fs::read(&secret_path).unwrap(), blob);
    }
    let mut cross = config(&mock.url, None);
    cross.provider_kind = AiProviderKind::OpenAi;
    assert_eq!(
        f.service.save_config(cross).err().unwrap().code,
        "ai_offline_only"
    );
    let mut leak = config(&mock.url, None);
    leak.model_id = KEY.into();
    assert_eq!(
        f.service.save_config(leak).err().unwrap().code,
        "ai_key_in_config"
    );

    let restarted = f.reopened();
    let read = restarted.config_view().unwrap();
    assert!(read.enabled && read.has_api_key);
    assert_eq!(read.api_key_tail.as_deref(), Some("****87QX"));
    assert_eq!(read.base_url, mock.url);
    tauri::async_runtime::block_on(restarted.probe()).unwrap();
    let first = mock.request();
    assert_eq!(first.path, CHAT);
    assert_eq!(first.authorization, Some(format!("Bearer {KEY}")));
    assert_eq!(first.body["messages"].as_array().unwrap().len(), 1);
    assert!(first.body["messages"][0]["content"].as_str().unwrap().len() < 32);
    assert!(!first.body.to_string().contains(KEY));

    let cleared = restarted.clear_key().unwrap();
    assert!(!cleared.has_api_key && cleared.api_key_tail.is_none());
    assert!(!secret_path.exists());
    let restarted = f.reopened();
    assert!(!restarted.config_view().unwrap().has_api_key);
    tauri::async_runtime::block_on(restarted.probe()).unwrap();
    assert!(mock.request().authorization.is_none());
    mock.expect_quiet(Duration::from_millis(100));
    f.assert_no_scratch();
}

#[test]
fn bounded_png_video_audio_upload_note_isolation_and_stale_result() {
    let mock = Mock::new(vec![
        Reply::Suggest,
        Reply::Suggest,
        Reply::Expand(serde_json::json!({
            "asset_category": "音效SFX",
            "summary": "持续的合成音",
            "moods": ["空灵", "静谧"],
            "keywords": ["合成音", "单音"],
            "media_traits": "音高稳定"
        })),
        Reply::Invalid,
    ]);
    let f = Fixture::new();
    let tools = f.synthesize();
    let images = f.id(IMAGE);
    let video = f.id(VIDEO);
    let audio = f.id(AUDIO);
    let root = &f.library.root_id;
    let db = &f.library.state.db;
    let note = db
        .upsert_note(&images, NOTE.into(), &f.library.state.device_id)
        .unwrap();
    let source_bytes =
        [IMAGE, VIDEO, AUDIO].map(|name| fs::read(f.library.root.join(name)).unwrap());
    assert_eq!(
        tools.stream_property(&f.library.root.join(AUDIO), "a:0", "sample_rate"),
        "48000"
    );
    f.service.save_config(config(&mock.url, Some(KEY))).unwrap();
    mock.expect_quiet(QUIET); // save/scan/query must not implicitly send any media
    assert_eq!(
        f.service.get_asset(&images, Some(root)).unwrap().is_none(),
        true
    );
    let other = uuid::Uuid::new_v4().to_string();
    assert!(f.service.recognize(images.clone(), Some(other)).is_err());
    for id in [&images, &video, &audio] {
        f.service.recognize(id.clone(), Some(root.clone())).unwrap();
        let req = mock.request();
        assert_eq!(req.authorization, Some(format!("Bearer {KEY}")));
        let parts = media(&req);
        assert_eq!(parts.len(), 1);
        if id == &images {
            assert_image(&parts[0], &source_bytes[0]);
        } else if id == &video {
            assert_video(&parts[0], &source_bytes[1]);
        } else {
            assert_audio(&tools, &parts[0], &source_bytes[2]);
        }
        wait_idle(&f.service);
        let row = f.service.get_asset(id, Some(root)).unwrap().unwrap();
        assert!(
            matches!(row.status, clipex_lib::models::AiStatus::Ready),
            "{row:?}"
        );
        assert!(!row.stale);
        assert_eq!(row.moods, ["空灵", "静谧"]);
        if id == &audio {
            assert_eq!(row.keywords, ["合成音", "单音"]);
        } else {
            assert_eq!(row.keywords, ["灯塔", "海岸"]);
        }
        assert_eq!(row.provider_kind, AiProviderKind::Local);
        assert_eq!(row.model_id, "fixture-model");
        f.assert_no_scratch();
    }
    assert_eq!(ai_ids(&f, "空灵").len(), 3);
    assert_eq!(ai_ids(&f, "灯塔").len(), 2);
    assert_eq!(ai_ids(&f, "合成音"), [audio.clone()]);
    for (i, name) in [IMAGE, VIDEO, AUDIO].into_iter().enumerate() {
        assert_eq!(
            fs::read(f.library.root.join(name)).unwrap(),
            source_bytes[i]
        );
    }
    let detail = db.get_asset_detail(&images).unwrap();
    assert_eq!(detail.note_body, NOTE);
    assert_eq!(detail.note_updated_at, Some(note.updated_at));
    assert!(detail.tags.is_empty());
    assert_eq!(note_ids(&f, "手写旁注"), [images.clone()]);

    // Replace the source in place without rescanning: live fingerprint must invalidate the row.
    f.write_image(IMAGE, 107);
    assert!(
        f.service
            .get_asset(&images, Some(root))
            .unwrap()
            .unwrap()
            .stale
    );
    f.service
        .recognize(video.clone(), Some(root.clone()))
        .unwrap();
    assert_eq!(media(&mock.request()).len(), 1);
    wait_idle(&f.service);
    let failed = f.service.get_asset(&video, Some(root)).unwrap().unwrap();
    assert!(
        matches!(failed.status, clipex_lib::models::AiStatus::Failed),
        "{failed:?}"
    );
    assert_eq!(failed.error_code.as_deref(), Some("ai_response_invalid"));
    assert!(!ai_ids(&f, "空灵").contains(&video));
    f.service.clear_asset(&audio, Some(root)).unwrap();
    assert!(f.service.get_asset(&audio, Some(root)).unwrap().is_none());
    assert!(ai_ids(&f, "合成音").is_empty());
    assert_eq!(db.get_asset_detail(&images).unwrap().note_body, NOTE);
    mock.expect_quiet(QUIET);
    f.assert_no_scratch();
}
