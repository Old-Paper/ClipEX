// 职责：离线验证语义扩写的隐私边界、严格解析和缓存隔离。
// 输入：合成提供者设置、查询、密钥、响应及单调时钟。
// 输出：关于请求参数、返回值过滤与缓存淘汰的断言。
use super::*;
use crate::{ai::config, models::AiProviderPreset};

fn endpoint(preset: AiProviderPreset, disable: bool) -> Endpoint {
    let (kind, url, model) = match preset {
        AiProviderPreset::Gemini => (AiProviderKind::Gemini, "https://example.invalid", "gemini"),
        AiProviderPreset::CustomOrLocal => {
            (AiProviderKind::Local, "http://localhost:8080", "local")
        }
        _ => (AiProviderKind::OpenAi, "https://example.invalid/v1", "chat"),
    };
    config::validate_connection(kind, url, model, Some(preset), disable).unwrap()
}

#[test]
fn request_only_has_constant_instructions_and_user_text() {
    let query = "为片头找温柔的钢琴配乐";
    let local = request_body(&endpoint(AiProviderPreset::CustomOrLocal, false), query);
    assert_eq!(
        local,
        json!({
            "model":"local", "messages":[{"role":"system","content":INSTRUCTIONS}, {"role":"user","content":query}], "max_tokens":512
        })
    );
    let qwen = request_body(&endpoint(AiProviderPreset::QwenOmni, true), query);
    assert_eq!(qwen["enable_thinking"], false);
    assert_eq!(qwen["stream"], true);
    assert_eq!(qwen["modalities"], json!(["text"]));
    let deepseek = request_body(&endpoint(AiProviderPreset::Deepseek, true), query);
    assert_eq!(deepseek["thinking"], json!({"type":"disabled"}));
    assert_eq!(deepseek["response_format"], json!({"type":"json_object"}));
    let gemini = request_body(&endpoint(AiProviderPreset::Gemini, false), query);
    assert_eq!(
        gemini["contents"],
        json!([{"role":"user","parts":[{"text":query}]}])
    );
    assert_eq!(
        gemini["generationConfig"]["responseMimeType"],
        "application/json"
    );
}

#[test]
fn strict_object_and_terms_never_surface_raw_response_or_key() {
    for text in [
        "[[], [], []]",
        "{}",
        r#"{"categories":[],"moods":[],"keywords":[],"extra":true}"#,
        r#"{"categories":[],"moods":[],"keywords":[7]}"#,
        r#"{"categories":[],"moods":[],"keywords":[],"keywords":[]}"#,
        "```json\n{\"categories\":[],\"moods\":[],\"keywords\":[]}\n```",
        r#"{"categories":[],"moods":[],"keywords":["ＤＵＭＭＹ key"]}"#,
    ] {
        assert_eq!(
            parse(text, Some("dummykey")).unwrap_err().code,
            "ai_search_response_invalid"
        );
    }
    let long = "钢".repeat(41);
    let value = parse(
        &json!({
            "categories":[" BGM配乐 ","bad","BGM配乐","音效SFX","人声旁白","空镜视频"],
            "moods":["安静","安静"," ＨＤ ","hd","轻快","安详","优美","兴奋"],
            "keywords":["C:\\private\\foo.mp3","https://example.invalid", "a\nprompt", long],
        })
        .to_string(),
        None,
    )
    .unwrap();
    assert_eq!(value.categories, ["BGM配乐", "音效SFX", "人声旁白"]);
    assert_eq!(value.moods, ["安静", "HD", "轻快", "安详", "优美"]);
    assert_eq!(value.keywords, ["钢".repeat(40)]);
}

#[test]
fn key_is_segregated_by_route_provider_model_settings_and_credential() {
    let proxy = ResolvedProxy::direct();
    let remote_proxy = ResolvedProxy::manual("http://127.0.0.1:5555").unwrap();
    let qwen = endpoint(AiProviderPreset::QwenOmni, true);
    let key = identity(&qwen, &proxy, Some("one"), "搜索");
    assert_ne!(key, identity(&qwen, &proxy, Some("two"), "搜索"));
    assert_ne!(key, identity(&qwen, &proxy, None, "搜索"));
    assert_ne!(key, identity(&qwen, &proxy, Some("one"), "搜索词"));
    assert_ne!(key, identity(&qwen, &remote_proxy, Some("one"), "搜索"));
    for changed in [
        endpoint(AiProviderPreset::QwenOmni, false),
        endpoint(AiProviderPreset::Deepseek, true),
    ] {
        assert_ne!(key, identity(&changed, &proxy, Some("one"), "搜索"));
    }
    let mut changed = qwen;
    changed.model = "different-model".to_owned();
    assert_ne!(key, identity(&changed, &proxy, Some("one"), "搜索"));
}

#[test]
fn cache_capacity_ttl_and_recency_are_independent() {
    let cache = ExpansionCache::default();
    let now = Instant::now();
    for index in 0..CACHE_SIZE as u8 {
        cache.put([index; 32], AiExpansion::default(), now);
    }
    assert!(cache.get([0; 32], now + Duration::from_secs(1)).is_some());
    cache.put(
        [64; 32],
        AiExpansion::default(),
        now + Duration::from_secs(2),
    );
    assert!(cache.get([1; 32], now + Duration::from_secs(2)).is_none());
    assert!(cache
        .get([0; 32], now + CACHE_TTL - Duration::from_secs(1))
        .is_some());
    assert!(cache.get([0; 32], now + CACHE_TTL).is_none());
    assert!(cache.get([64; 32], now + CACHE_TTL).is_some());
}
