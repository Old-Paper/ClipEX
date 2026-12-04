// 职责：验证版权迁移、结构化 CRUD、外链和跨机同步的安全与兼容性。
// 输入：Windows 临时 SQLite 库、合成证书及离线 Rclone 本地别名。
// 输出：不触碰真实数据的持久化、LWW、兼容和坏条目隔离断言。
#![cfg(all(windows, debug_assertions))]

#[path = "support/stage3_folder_order_fixture.rs"]
#[allow(dead_code)]
mod fixture;
#[path = "support/stage4b_rights_db.rs"]
mod rights_db;

use std::fs;

use clipex_lib::{
    cancel::CancelToken,
    folders::mount_root,
    media::scan_root,
    models::{AssetCardQuery, LicenseStatus, SaveAssetRightsRequest},
    state::AppState,
};
use fixture::{now_ms, Pair, ALPHA, CHARLIE};
use serde_json::{json, Value};

const CERT: &str = "Synthetic official license\r\n授权 ✓ <script>text only</script>\r\n";
const URL: &str = "https://pixabay.com/music/example-8421/?ref=fixture";
const ID: &str = "8421";
const NOTE: &str = "手写备注：不要由版权卡覆盖";

fn request(asset: &str) -> SaveAssetRightsRequest {
    SaveAssetRightsRequest {
        asset_id: asset.into(),
        license_status: LicenseStatus::RoyaltyFree,
        source_platform: "Pixabay".into(),
        author_name: "合成作者".into(),
        source_url: URL.into(),
        source_asset_id: ID.into(),
        license_label: "Pixabay Content License".into(),
        downloaded_at: Some(1_770_000_000_000),
        certificate_text: Some(CERT.into()),
    }
}

fn listed(state: &AppState, name: &str) -> String {
    state
        .db
        .list_asset_cards(AssetCardQuery {
            limit: 20,
            ..Default::default()
        })
        .unwrap()
        .items
        .into_iter()
        .find(|card| card.file_name.as_deref() == Some(name))
        .unwrap()
        .asset_id
}

#[test]
fn real_rclone_backup_restore_replay_and_newer_local_rights() {
    let pair = Pair::new();
    let cancel = CancelToken::new();
    scan_root(&pair.a, &pair.a_root, false, &cancel).unwrap();
    let id = listed(&pair.a, "sample.png");
    let original = pair.a.db.save_asset_rights(request(&id), ALPHA).unwrap();
    pair.a.db.upsert_note(&id, NOTE.into(), None, ALPHA).unwrap();
    pair.a
        .db
        .set_asset_rating(vec![id.clone()], 4, ALPHA)
        .unwrap();
    let outer = pair.a.data_dir.parent().unwrap().join("unselected");
    fs::create_dir(&outer).unwrap();
    fs::write(outer.join("private.txt"), b"unselected media").unwrap();
    let outside = mount_root(&pair.a, &outer).unwrap();
    scan_root(&pair.a, &outside.root_id, false, &cancel).unwrap();
    let hidden_id = listed(&pair.a, "private.txt");
    let mut hidden = request(&hidden_id);
    hidden.source_asset_id = "DO_NOT_EXPORT".into();
    pair.a.db.save_asset_rights(hidden, ALPHA).unwrap();

    pair.backup();
    let text = pair.backup_snapshot();
    let wire: Value = serde_json::from_str(&text).unwrap();
    let rights = wire["asset_rights"].as_array().unwrap();
    assert_eq!(rights.len(), 1);
    assert_eq!(rights[0]["asset_id"], id);
    for key in [
        "root_id",
        "absolute_path",
        "display_path",
        "path_key",
        "rel_path",
    ] {
        assert!(rights[0].get(key).is_none(), "leaked {key}");
    }
    assert!(!text.contains("DO_NOT_EXPORT"));
    assert!(!text.contains(&pair.a_root));
    pair.restore();
    assert_eq!(
        fs::read(pair.restored.join("bravo/sample.png")).unwrap(),
        b"synthetic media bytes"
    );
    let root_b = pair.mount_restored();
    scan_root(&pair.b, &root_b, false, &cancel).unwrap();
    assert_eq!(listed(&pair.b, "sample.png"), id);
    let restored = pair.b.db.get_asset_rights(&id).unwrap().unwrap();
    assert_eq!(restored.license_status, LicenseStatus::RoyaltyFree);
    assert_eq!(restored.source_url, URL);
    assert_eq!(restored.source_asset_id, ID);
    assert_eq!(restored.certificate_text.as_bytes(), CERT.as_bytes());
    assert_eq!(
        (restored.updated_at, restored.device_id),
        (original.updated_at, original.device_id)
    );
    assert_eq!(pair.b.db.get_asset_detail(&id).unwrap().note_body, NOTE);
    assert_eq!(pair.b.db.get_asset_detail(&id).unwrap().card.rating, 4);

    // Even the same version must replay without issuing an UPDATE.
    pair.b
        .db
        .writer()
        .execute(|c| {
            c.execute_batch(
                "CREATE TRIGGER reject_rights_replay BEFORE UPDATE ON asset_rights \
         BEGIN SELECT RAISE(ABORT,'unnecessary write'); END;",
            )
        })
        .unwrap();
    pair.pull();
    pair.b
        .db
        .writer()
        .execute(|c| c.execute_batch("DROP TRIGGER reject_rights_replay"))
        .unwrap();
    let mut edit = request(&id);
    edit.license_status = LicenseStatus::ReferenceOnly;
    let local = pair
        .b
        .db
        .save_asset_rights(edit, &pair.b.device_id)
        .unwrap();
    assert!(local.updated_at > original.updated_at);
    pair.pull();
    let after = pair.b.db.get_asset_rights(&id).unwrap().unwrap();
    assert_eq!(after.license_status, LicenseStatus::ReferenceOnly);
    assert_eq!(after.updated_at, local.updated_at);
    assert_eq!(after.device_id, pair.b.device_id);
}

#[test]
fn legacy_and_malformed_committed_snapshots_preserve_core_metadata() {
    let pair = Pair::new();
    scan_root(&pair.a, &pair.a_root, false, &CancelToken::new()).unwrap();
    let id = listed(&pair.a, "sample.png");
    pair.a.db.upsert_note(&id, NOTE.into(), None, ALPHA).unwrap();
    pair.a
        .db
        .set_asset_rating(vec![id.clone()], 3, ALPHA)
        .unwrap();
    pair.backup();
    let mut original: Value = serde_json::from_str(&pair.backup_snapshot()).unwrap();
    assert!(original.get("asset_rights").is_none());
    pair.restore();
    assert_eq!(pair.b.db.get_asset_detail(&id).unwrap().note_body, NOTE);
    assert!(pair.b.db.get_asset_rights(&id).unwrap().is_none());

    let records = original["records"].as_array_mut().unwrap();
    for record in records.iter_mut() {
        record["updated_at"] = json!(now_ms() + 30_000);
        record["device_id"] = json!(CHARLIE);
        match record["kind"].as_str() {
            Some("asset") => record["data"]["rating"] = json!(5),
            Some("note") => record["data"]["body"] = json!("来自扩展有坏条目的快照"),
            _ => {}
        }
    }
    let candidate = json!({"asset_id":id,"license_status":"royalty_free","source_platform":"Pixabay",
        "source_url":URL,"updated_at":now_ms() + 10_000,"device_id":CHARLIE});
    let mut bad_status = candidate.clone();
    bad_status["license_status"] = json!("unknown_enum");
    let mut bad_url = candidate.clone();
    bad_url["source_url"] = json!("file:///secret.txt");
    let mut large_cert = candidate.clone();
    large_cert["certificate_text"] = json!("x".repeat(256 * 1024 + 1));
    large_cert["certificate_saved_at"] = large_cert["updated_at"].clone();
    let mut no_clock = candidate.clone();
    no_clock.as_object_mut().unwrap().remove("updated_at");
    let mut future = candidate.clone();
    future["updated_at"] = json!(now_ms() + 600_000);
    let mut bad_device = candidate.clone();
    bad_device["device_id"] = json!("not-a-device");
    let mut too_long = candidate.clone();
    too_long["source_asset_id"] = json!("a".repeat(129));
    pair.commit_raw(CHARLIE, |mut envelope| {
        envelope["records"] = json!(records);
        envelope["asset_rights"] = json!([
            false, null, bad_status, bad_url, large_cert, no_clock, future, bad_device, too_long
        ]);
        envelope.to_string()
    });
    pair.pull();
    let detail = pair.b.db.get_asset_detail(&id).unwrap();
    assert_eq!(detail.note_body, "来自扩展有坏条目的快照");
    assert_eq!(detail.card.rating, 5);
    assert!(pair.b.db.get_asset_rights(&id).unwrap().is_none());

    pair.commit_raw(CHARLIE, |mut envelope| {
        let mut other_asset = candidate.clone();
        other_asset["asset_id"] = json!(uuid::Uuid::new_v4().to_string());
        let mut tied = candidate.clone();
        tied["device_id"] = json!(ALPHA);
        tied["license_status"] = json!("reference_only");
        envelope["records"] = json!(records);
        envelope["asset_rights"] = json!([candidate, false, other_asset, tied]);
        envelope.to_string()
    });
    pair.pull();
    let restored = pair.b.db.get_asset_rights(&id).unwrap().unwrap();
    assert_eq!(restored.license_status, LicenseStatus::RoyaltyFree);
    assert_eq!(restored.device_id, CHARLIE);
    assert_eq!(pair.b.db.get_asset_detail(&id).unwrap().card.rating, 5);
}
