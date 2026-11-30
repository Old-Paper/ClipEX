// 职责：离线验证配置兼容、端点校验及凭据隔离。
// 输入：临时设置目录、合成连接参数和测试密钥。
// 输出：针对连接权限与密钥迁移限制的断言。
use super::*;
use crate::models::AiProviderPreset;

#[test]
fn fresh_qwen_and_existing_settings_load_without_implicit_conversion() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let fresh = load(path);
    assert_eq!(fresh.preset, Some(AiProviderPreset::QwenOmni));
    assert!(fresh.audio_enabled && fresh.disable_thinking && !fresh.enabled);

    fs::write(path.join(CONFIG), r#"{"enabled":true,"provider_kind":"openai","base_url":"https://example.invalid/v1","model_id":"legacy-model","audio_enabled":false}"#).unwrap();
    let legacy = load(path);
    assert_eq!(legacy.preset, None);
    assert!(legacy.enabled && !legacy.audio_enabled && !legacy.disable_thinking);
    assert_eq!(legacy.provider_kind, AiProviderKind::OpenAi);
    assert_eq!(legacy.model_id, "legacy-model");
    assert_eq!(
        endpoint(&legacy, false).unwrap().url.host_str(),
        Some("example.invalid")
    );
}

#[test]
fn older_settings_default_interval_by_normalized_provider() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(CONFIG);
    assert_eq!(load(dir.path()).batch_interval_ms, 0);
    for (kind, preset, expected) in [
        ("gemini", None, 4_200),
        ("openai", Some("gemini"), 4_200),
        ("gemini", Some("qwen_omni"), 0),
        ("gemini", Some("deepseek"), 0),
        ("openai", Some("custom_or_local"), 0),
        ("local", Some("custom_or_local"), 0),
        ("openai", None, 0),
        ("local", None, 0),
    ] {
        let config = serde_json::json!({"provider_kind": kind, "preset": preset});
        fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
        assert_eq!(load(dir.path()).batch_interval_ms, expected, "{kind}/{preset:?}");
    }
}

#[test]
fn interval_bounds_and_gemini_model_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let mut previous = load(path);
    for (interval, expected) in [(None, 4_200), (Some(0), 0), (None, 0), (Some(60_000), 60_000)] {
        previous = save(path, &previous, AiConfigUpdate {
            preset: Some(AiProviderPreset::Gemini),
            model_id: "  gemini-synthetic-user-choice  ".into(),
            batch_interval_ms: interval,
            ..Default::default()
        }, false).unwrap();
        let restored = load(path);
        assert_eq!(restored, previous);
        assert_eq!(restored.batch_interval_ms, expected);
        assert_eq!(restored.model_id, "gemini-synthetic-user-choice");
    }
    let invalid = AiConfigUpdate {
        preset: Some(AiProviderPreset::Gemini),
        batch_interval_ms: Some(60_001),
        ..Default::default()
    };
    assert_eq!(save(path, &previous, invalid, false).unwrap_err().code, "ai_batch_interval_invalid");
    assert_eq!(load(path).batch_interval_ms, 60_000);
    assert!(serde_json::from_str::<AiConfigUpdate>(r#"{"batch_interval_ms":-1}"#).is_err());
}

#[test]
fn preset_custom_requires_explicit_loopback_port_and_model() {
    let mut settings = AiConfig {
        provider_kind: AiProviderKind::Local,
        model_id: "local-test".to_owned(),
        preset: Some(AiProviderPreset::CustomOrLocal),
        ..AiConfig::default()
    };
    presets::normalize(&mut settings);
    assert_eq!(settings.provider_kind, AiProviderKind::Local);
    for base in [
        "",
        "https://localhost",
        "http://localhost",
        "http://127.1:8080",
        "https://example.invalid:443",
    ] {
        settings.base_url = base.to_owned();
        assert!(endpoint(&settings, false).is_err(), "{base}");
    }
    settings.base_url = "http://127.0.0.1:80".to_owned();
    assert!(endpoint(&settings, true).is_ok());
    settings.model_id.clear();
    assert!(endpoint(&settings, true).is_err());
}

fn custom(kind: AiProviderKind, base_url: &str, key: Option<&str>) -> AiConfigUpdate {
    AiConfigUpdate {
        enabled: true,
        provider_kind: kind,
        preset: Some(AiProviderPreset::CustomOrLocal),
        base_url: base_url.to_owned(),
        model_id: "custom-test".to_owned(),
        api_key: key.map(str::to_owned),
        ..AiConfigUpdate::default()
    }
}

#[test]
fn custom_https_preserves_protocol_and_requires_key_to_connect() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let initial = load(path);
    for (kind, url) in [
        (AiProviderKind::OpenAi, "http://example.invalid/v1"),
        (AiProviderKind::Gemini, "https://example.invalid/v1"),
    ] {
        assert!(save(path, &initial, custom(kind, url, None), false).is_err());
    }
    let update = custom(AiProviderKind::OpenAi, "https://example.invalid/v1", None);
    let next = save(path, &initial, update, false).unwrap();
    assert_eq!(load(path), next);
    assert_eq!(next.provider_kind, AiProviderKind::OpenAi);
    assert_eq!(
        endpoint(&next, false).unwrap().url.path(),
        "/v1/chat/completions"
    );
    assert!(endpoint(&next, true).is_err());
    assert_eq!(
        connection(path, &next, false).err().unwrap().code,
        "ai_key_required"
    );
}

#[cfg(windows)]
#[test]
fn endpoint_and_protocol_changes_never_reuse_previous_dpapi_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let qwen = save(
        path,
        &load(path),
        AiConfigUpdate {
            preset: Some(AiProviderPreset::QwenOmni),
            enabled: true,
            api_key: Some("qwen-dummy-key".into()),
            ..AiConfigUpdate::default()
        },
        false,
    )
    .unwrap();
    let https_one = "https://first.example.invalid/v1";
    let https_two = "https://second.example.invalid/v1";
    let cloud = save(
        path,
        &qwen,
        custom(AiProviderKind::OpenAi, https_one, None),
        false,
    )
    .unwrap();
    assert!(secret::load(path).unwrap().is_none());
    let keyed = save(
        path,
        &cloud,
        custom(AiProviderKind::OpenAi, https_one, Some("custom-dummy-key")),
        false,
    )
    .unwrap();
    assert!(connection(path, &keyed, false).unwrap().1.is_some());
    let switched = save(
        path,
        &keyed,
        custom(AiProviderKind::OpenAi, https_two, None),
        false,
    )
    .unwrap();
    assert_eq!(
        connection(path, &switched, false).err().unwrap().code,
        "ai_key_required"
    );
    let keyed = save(
        path,
        &switched,
        custom(AiProviderKind::OpenAi, https_two, Some("custom-dummy-key")),
        false,
    )
    .unwrap();
    let loopback = save(
        path,
        &keyed,
        custom(AiProviderKind::Local, "http://127.0.0.1:8080", None),
        false,
    )
    .unwrap();
    assert!(connection(path, &loopback, false).unwrap().1.is_none());
}
