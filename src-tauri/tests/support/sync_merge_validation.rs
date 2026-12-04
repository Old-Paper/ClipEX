// 职责：验证无效快照在首条写入前被拒绝。
// 输入：缺失、越界、重复和不可携带的字段。
// 输出：整份快照未影响库和冲突目录的断言。
use super::*;
use clipex_lib::sync::merge::merge_metadata_snapshot_checked;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn rejects_invalid_snapshots_before_writing_any_record() {
    let temp = tempfile::tempdir().unwrap();
    let db = AppDb::open(&temp.path().join("library.db")).unwrap();
    let archive = temp.path().join("conflicts");
    let seed = || envelope(vec![asset(NOW, ALPHA), note("不得入库", NOW, ALPHA)]);
    for (pointer, invalid) in [
        ("/schema_version", json!(2)),
        ("/library_id", json!(OTHER)),
        ("/device_id", json!(null)),
        ("/snapshot_id", json!("")),
        ("/records/1/updated_at", json!(NOW + 300_001)),
        ("/records/1/updated_at", json!(-1)),
        ("/records/1/updated_at", json!(null)),
        ("/records/1/asset_id", json!(OTHER)),
        ("/records/1/device_id", json!("invalid")),
        ("/records/1/data/body", json!(null)),
        ("/records/0/data/rating", json!(6)),
        ("/records/0/data/size_bytes", json!(123)),
        ("/records/0/data/size_bytes", json!("-1")),
        ("/records/0/data/size_bytes", json!("9223372036854775808")),
    ] {
        let mut candidate = seed();
        *candidate.pointer_mut(pointer).unwrap() = invalid;
        assert!(
            merge_metadata_snapshot(
                &db,
                LIBRARY,
                &serde_json::to_vec(&candidate).unwrap(),
                &archive,
                NOW
            )
            .is_err(),
            "{pointer}"
        );
    }
    for field in ["records", "device_id", "schema_version"] {
        let mut candidate = seed();
        candidate.as_object_mut().unwrap().remove(field);
        assert!(merge_metadata_snapshot(
            &db,
            LIBRARY,
            &serde_json::to_vec(&candidate).unwrap(),
            &archive,
            NOW
        )
        .is_err());
    }
    assert!(merge(&db, &archive, vec![asset(NOW, ALPHA), asset(NOW, BRAVO)]).is_err());
    for invalid in [
        json!([{"slot":1,"l":50.0,"a":0.0,"b":0.0}]),
        json!([{"slot":0,"l":101.0,"a":0.0,"b":0.0}]),
        json!([{"slot":0,"l":50.0,"a":0.0,"b":0.0}, {"slot":0,"l":55.0,"a":0.0,"b":0.0}]),
        json!((0..6)
            .map(|slot| json!({"slot":slot,"l":50.0,"a":0.0,"b":0.0}))
            .collect::<Vec<_>>()),
    ] {
        let mut bad = labels(NOW, ALPHA);
        bad["data"]["colors"] = invalid;
        assert!(merge(&db, &archive, vec![asset(NOW, ALPHA), bad]).is_err());
    }
    let mut bad = note("nota", NOW, ALPHA);
    bad["data"]["extra_json"] = json!({"x-description":{"original":"C:\\private\\secret"}});
    assert!(merge(&db, &archive, vec![asset(NOW, ALPHA), bad]).is_err());
    let duplicate_field = seed()
        .to_string()
        .replace("\"rating\":4", "\"rating\":2,\"rating\":4");
    assert!(
        merge_metadata_snapshot(&db, LIBRARY, duplicate_field.as_bytes(), &archive, NOW).is_err()
    );
    assert!(db.get_asset_detail(ASSET).is_err());
    assert!(!archive.exists());
}

#[test]
fn local_edits_strictly_advance_imported_clocks() {
    let temp = tempfile::tempdir().unwrap();
    let db = AppDb::open(&temp.path().join("library.db")).unwrap();
    let archive = temp.path().join("conflicts");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let ahead = now + 240_000;
    let incoming = envelope(vec![
        asset(ahead, ALPHA),
        note("远端编辑", ahead, ALPHA),
        labels(ahead, ALPHA),
    ]);
    merge_metadata_snapshot(
        &db,
        LIBRARY,
        &serde_json::to_vec(&incoming).unwrap(),
        &archive,
        now,
    )
    .unwrap();
    assert_eq!(
        db.upsert_note(ASSET, "本机编辑".into(), Some(ahead), BRAVO)
            .unwrap(),
        clipex_lib::models::NoteWriteResult::Saved(clipex_lib::models::NoteSaveResult {
            updated_at: ahead + 1,
            has_note: true,
        })
    );
    db.set_asset_tags(ASSET, vec!["本机".into()], BRAVO)
        .unwrap();
    db.set_asset_rating(vec![ASSET.into()], 5, BRAVO).unwrap();
    let snapshot = export(&db, &temp.path().join("edited.json"));
    for record in snapshot["records"].as_array().unwrap() {
        assert_eq!(record["updated_at"], ahead + 1);
        assert_eq!(record["device_id"], BRAVO);
    }
}

#[test]
fn cloud_object_identity_is_bound_to_validated_json() {
    let temp = tempfile::tempdir().unwrap();
    let db = AppDb::open(&temp.path().join("library.db")).unwrap();
    let archive = temp.path().join("conflicts");
    let mut snapshot = envelope(vec![asset(NOW, ALPHA)]);
    snapshot["exported_at"] = json!(NOW);
    snapshot["x-future-compatible"] = json!({"new-option": true});
    let encoded = serde_json::to_vec(&snapshot).unwrap();
    for (device, snapshot) in [(BRAVO, SNAPSHOT), (ALPHA, OTHER)] {
        assert!(merge_metadata_snapshot_checked(
            &db, LIBRARY, device, snapshot, &encoded, &archive, NOW
        )
        .is_err());
        assert!(db.get_asset_detail(ASSET).is_err());
    }
    assert_eq!(
        merge_metadata_snapshot_checked(&db, LIBRARY, ALPHA, SNAPSHOT, &encoded, &archive, NOW)
            .unwrap()
            .applied,
        1
    );
    snapshot["schema_version"] = json!(u64::MAX);
    snapshot["records"] = json!("future envelope layout");
    let future = serde_json::to_vec(&snapshot).unwrap();
    assert!(matches!(
        merge_metadata_snapshot(&db, LIBRARY, &future, &archive, NOW),
        Err(MergeError::UnsupportedVersion(u64::MAX))
    ));
}
