// 职责：验证配置结构体 `#[serde(default)]`、未知键保留与 DTO 序列化形状。
// 输入：空 JSON `{}`、带未知键的 JSON、样例 Asset/AssetCardView。
// 输出：cargo test 断言结果；不读写磁盘上的设置文件。
use clipex_lib::models::*;

#[test]
fn app_settings_from_empty_json() {
    let s: AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(s, AppSettings::default());
    assert_eq!(s.memory_tier, MemoryTier::OneGib);
    assert_eq!(s.sync.mode, SyncMode::Disabled);
}

#[test]
fn sync_config_from_empty_json() {
    let c: SyncConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(c, SyncConfig::default());
    assert_eq!(c.idle_secs, 300);
    assert_eq!(c.backup_root_name, "ClipEX_Backup");
    assert_eq!(c.proxy_mode, ProxyMode::Auto);
}

#[test]
fn partial_and_unknown_keys_round_trip() {
    let raw =
        r#"{"memory_tier":"two_gib","future_flag":{"x":1},"sync":{"idle_secs":600,"ext.k":true}}"#;
    let s: AppSettings = serde_json::from_str(raw).unwrap();
    assert_eq!(s.memory_tier, MemoryTier::TwoGib);
    assert_eq!(s.sync.idle_secs, 600);
    assert_eq!(s.sync.backup_root_name, "ClipEX_Backup");
    let back = serde_json::to_value(&s).unwrap();
    assert_eq!(back["future_flag"]["x"], 1);
    assert_eq!(back["sync"]["ext.k"], true);
}

#[test]
fn asset_size_travels_as_decimal_string() {
    let a = Asset {
        asset_id: "24444444-4444-4444-8444-444444444444".into(),
        size_bytes: 1024,
        fingerprint: "fp1:0".into(),
        rating: 4,
        updated_at: 1_800_000_000_000,
        device_id: "22222222-2222-4222-8222-222222222222".into(),
        extra_json: ExtraJson::new(),
    };
    let v = serde_json::to_value(&a).unwrap();
    assert_eq!(v["size_bytes"], "1024");
    assert_eq!(serde_json::from_value::<Asset>(v).unwrap(), a);
}

#[test]
fn card_view_uses_snake_case_and_nulls() {
    let c = AssetCardView {
        asset_id: "24444444-4444-4444-8444-444444444444".into(),
        rating: 0,
        file_name: None,
        media_type: Some(MediaType::Video),
        ext: Some("mkv".into()),
        width: None,
        height: None,
        duration_ms: None,
        thumb_status: Some(ThumbStatus::Unsupported),
        thumb_rel_path: None,
        has_note: false,
        size_bytes: None,
        copyright_status: None,
        copyright_status_manual: None,
        copyright_source: None,
    };
    let v = serde_json::to_value(&c).unwrap();
    assert_eq!(v["media_type"], "video");
    assert_eq!(v["thumb_status"], "unsupported");
    assert!(v["file_name"].is_null() && v["thumb_rel_path"].is_null());
    assert!(v["size_bytes"].is_null());
    let zero = AssetCardView {
        size_bytes: Some("0".into()),
        ..c
    };
    assert_eq!(serde_json::to_value(zero).unwrap()["size_bytes"], "0");
}
