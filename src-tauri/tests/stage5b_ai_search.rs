// 职责：验证 STEP 13-B 作用域、预设与纯文本语义降级，不连接公网。
// 输入：两个临时库、合成素材、本机 DPAPI 与 127.0.0.1 随机端口 Mock。
// 输出：排序、分页、权限边界、持久化、私密字段隔离与超时断言。
#[path = "support/stage5a_ai_mock.rs"]
#[allow(dead_code)]
mod mock;

#[path = "support/stage5b_ai_fixture.rs"]
mod fixture;

use clipex_lib::{
    ai::preset_console_url,
    models::{AiConfigUpdate, AiProviderKind, AiProviderPreset, AiSearchMode},
};
use fixture::{request, Fixture, PRIVATE_FILE, PRIVATE_NOTE, QUERY};
use mock::{Mock, Reply};
use serde_json::json;
use std::{
    fs,
    sync::mpsc,
    time::{Duration, Instant},
};

#[tokio::test]
async fn local_sentence_ranking_pagination_scopes_and_facets() {
    let f = Fixture::new();
    let search = f.service();
    let mut q = request(Some(&f.a), QUERY, AiSearchMode::Local);
    q.query.limit = 1;
    let first = search.search_assets(q.clone()).await.unwrap();
    assert_eq!(first.page.total, 2);
    assert_eq!(first.page.items[0].asset_id, f.winner);
    let why = &first.reasons[0].reasons;
    assert!(
        (2..=3).contains(&why.len())
            && why
                .iter()
                .any(|reason| reason.contains("情绪") || reason.contains("分类")),
        "{why:?}"
    );
    let mut by_name = q.clone();
    by_name.query.sort_field = Some(clipex_lib::models::AssetSortField::Name);
    by_name.query.sort_dir = Some(clipex_lib::models::AssetSortDir::Desc);
    let sorted = search.search_assets(by_name.clone()).await.unwrap();
    assert_eq!(sorted.page.total, 2);
    assert_eq!(sorted.page.items[0].asset_id, f.weaker);
    by_name.query.offset = 1;
    let sorted_next = search.search_assets(by_name.clone()).await.unwrap();
    assert_eq!(sorted_next.page.items[0].asset_id, f.winner);
    by_name.query.limit = 0;
    let count = search.search_assets(by_name).await.unwrap();
    assert_eq!(count.page.total, 2);
    assert!(count.page.items.is_empty());
    q.query.offset = 1;
    assert_eq!(
        search.search_assets(q).await.unwrap().page.items[0].asset_id,
        f.weaker
    );
    assert_eq!(
        search
            .search_assets(request(Some(&f.b), QUERY, AiSearchMode::Local))
            .await
            .unwrap()
            .page
            .total,
        0
    );
    assert_eq!(
        search
            .search_assets(request(None, QUERY, AiSearchMode::Local))
            .await
            .unwrap()
            .page
            .items[0]
            .asset_id,
        f.winner
    );

    let a = f.state.db.ai_list_facets(Some(&f.a)).unwrap();
    let b = f.state.db.ai_list_facets(Some(&f.b)).unwrap();
    let cross = f.state.db.ai_list_facets(None).unwrap();
    assert!(a
        .categories
        .iter()
        .any(|row| row.value == "BGM配乐" && row.count == 1));
    assert!(!a.moods.iter().any(|row| row.value == "轻快"));
    assert_eq!(b.categories[0].value, "空镜视频");
    assert_eq!(b.moods[0].value, "轻快");
    assert_eq!(cross.categories.len(), 3);
    assert_eq!(cross.moods.len(), 4);
    let mut q = request(Some(&f.a), QUERY, AiSearchMode::Local);
    q.category = Some("BGM配乐".into());
    q.mood = Some("悬疑".into());
    q.query.folder_rel_path = Some("scene".into());
    q.query.tag_prefix = Some("后期".into());
    q.query.min_rating = Some(4);
    let result = search.search_assets(q.clone()).await.unwrap();
    assert_eq!(result.page.total, 1, "{result:?}");
    q.mood = Some("轻快".into());
    assert_eq!(search.search_assets(q).await.unwrap().page.total, 0);

    // Taking the disk directory offline must exclude it even before another scan.
    let root = f
        .state
        .db
        .list_roots()
        .unwrap()
        .into_iter()
        .find(|root| root.root_id == f.b)
        .unwrap();
    let path = std::path::Path::new(&root.display_path);
    fs::rename(path, path.with_file_name("LibB-offline")).unwrap();
    assert!(f
        .state
        .db
        .ai_list_facets(Some(&f.b))
        .unwrap()
        .categories
        .is_empty());
    let online = f.state.db.ai_list_facets(None).unwrap();
    assert_eq!(online.categories.len(), a.categories.len());
    assert_eq!(online.categories[0].value, a.categories[0].value);
    assert_eq!(online.categories[0].count, a.categories[0].count);
    for root in [Some(f.b.as_str()), None] {
        let result = search
            .search_assets(request(root, "草地", AiSearchMode::Local))
            .await
            .unwrap();
        assert_eq!(result.page.total, 0);
    }
}

#[test]
fn presets_persist_and_legacy_config_keeps_its_identity() {
    use AiProviderKind::{Local, OpenAi};
    use AiProviderPreset::*;
    let f = Fixture::new();
    let path = f.state.data_dir.join("ai-config.json");
    fs::write(&path, r#"{"enabled":false,"provider_kind":"gemini","base_url":"https://generativelanguage.googleapis.com","model_id":"gemini-2.5-flash","audio_enabled":true}"#).unwrap();
    let service = f.service();
    let legacy = service.config_view().unwrap();
    assert_eq!(legacy.model_id, "gemini-2.5-flash");
    assert_eq!(legacy.preset, None);
    assert!(!legacy.disable_thinking);
    for (preset, kind, base, model, audio, disable, console) in [
        (
            QwenOmni,
            OpenAi,
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
            "qwen3.8-omni-flash",
            true,
            true,
            Some("https://bailian.console.aliyun.com/"),
        ),
        (
            Gemini,
            AiProviderKind::Gemini,
            "https://generativelanguage.googleapis.com",
            "gemini-3.1-flash-lite",
            true,
            false,
            Some("https://aistudio.google.com/apikey"),
        ),
        (
            Deepseek,
            OpenAi,
            "https://api.deepseek.com/v1",
            "deepseek-flash",
            false,
            true,
            Some("https://platform.deepseek.com/api_keys"),
        ),
        (
            CustomOrLocal,
            Local,
            "http://127.0.0.1:11434/v1",
            "llava",
            false,
            false,
            None,
        ),
    ] {
        service
            .save_config(AiConfigUpdate {
                provider_kind: kind,
                preset: Some(preset),
                base_url: base.into(),
                model_id: model.into(),
                audio_enabled: audio,
                disable_thinking: disable,
                ..Default::default()
            })
            .unwrap();
        let restored = f.service().config_view().unwrap();
        assert_eq!(restored.preset, Some(preset));
        assert_eq!(restored.base_url, base);
        assert_eq!(restored.model_id, model);
        assert_eq!(restored.disable_thinking, disable);
        assert_eq!(preset_console_url(preset), console);
    }
    assert!(serde_json::from_str::<AiProviderPreset>(r#""https://example.invalid""#).is_err());
}

#[tokio::test]
async fn semantic_is_explicit_text_only_cached_and_degrades_to_local() {
    let f = Fixture::new();
    let (hold, blocked) = mpsc::channel();
    let mock = Mock::new(vec![
        Reply::Expand(
            json!({"categories":["BGM配乐","bogus"],"moods":["悬疑","悬疑"],"keywords":["追逐","../private"]}),
        ),
        Reply::RateLimited(1),
        Reply::Invalid,
        Reply::Hold(blocked),
    ]);
    let mut service = f.service();
    service.restrict_to_local(f.state.data_dir.join("offline-ai"));
    service
        .save_config(AiConfigUpdate {
            enabled: true,
            provider_kind: AiProviderKind::Local,
            preset: Some(AiProviderPreset::CustomOrLocal),
            base_url: format!("{}/v1", mock.url),
            model_id: "fixture".into(),
            ..Default::default()
        })
        .unwrap();
    let local = request(Some(&f.a), QUERY, AiSearchMode::Local);
    assert_eq!(
        service
            .search_assets(local.clone())
            .await
            .unwrap()
            .page
            .total,
        2
    );
    mock.expect_quiet(Duration::from_millis(50));
    let semantic = request(Some(&f.a), QUERY, AiSearchMode::Semantic);
    let first = service.search_assets(semantic.clone()).await.unwrap();
    assert!(!first.degraded);
    assert_eq!(first.expansion.categories, ["BGM配乐"]);
    assert_eq!(first.expansion.moods, ["悬疑"]);
    assert_eq!(first.expansion.keywords, ["追逐"]);
    let sent = mock.request();
    assert_eq!(sent.path, "/v1/chat/completions");
    assert_eq!(sent.authorization, None);
    let messages = sent.body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1], json!({"role":"user","content":QUERY}));
    let serialized = sent.body.to_string();
    for private in [
        PRIVATE_FILE,
        PRIVATE_NOTE,
        "alpha_private",
        "LibA",
        "LibB",
        "input_audio",
        "image_url",
        &f.a,
        &f.winner,
    ] {
        assert!(!serialized.contains(private), "privacy leak: {private}");
    }
    assert_eq!(
        service.search_assets(semantic).await.unwrap().expansion,
        first.expansion
    );
    mock.expect_quiet(Duration::from_millis(50));
    for text in [
        format!("{QUERY} 429"),
        format!("{QUERY} 解析失败"),
        format!("{QUERY} {}", "追".repeat(220)),
    ] {
        let start = Instant::now();
        let result = service
            .search_assets(request(Some(&f.a), &text, AiSearchMode::Semantic))
            .await
            .unwrap();
        assert!(result.degraded && result.expansion.categories.is_empty());
        assert_eq!(result.page.items[0].asset_id, f.winner);
        let captured = mock.request();
        let actual = captured.body["messages"][1]["content"].as_str().unwrap();
        assert_eq!(actual, text.chars().take(200).collect::<String>());
        if text.chars().count() > 200 {
            assert!((Duration::from_secs(9)..Duration::from_secs(13)).contains(&start.elapsed()));
        }
    }
    drop(hold);
}
