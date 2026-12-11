// 职责：验证音视频版权标识的离线快照往返、清除与旧端兼容。
// 输入：具真实迁移的临时资料库及合成设备、记录和时钟。
// 输出：独立版本、幂等以及无效标识不会影响核心记录的断言。
use std::{fs, path::Path};

use clipex_lib::{
    db::AppDb,
    models::CopyrightStatus,
    sync::merge::{export_metadata_snapshot, merge_metadata_snapshot, MergeReport},
};
use serde_json::{json, Value};

const LIBRARY: &str = "21111111-1111-4111-8111-111111111111";
const ALPHA: &str = "22222222-2222-4222-8222-222222222222";
const BRAVO: &str = "32222222-2222-4222-8222-222222222222";
const SNAPSHOT: &str = "23333333-3333-4333-8333-333333333333";
const ASSET: &str = "24444444-4444-4444-8444-444444444444";
const KEY: &str = "x-clipex-copyright-status";
const NOW: i64 = 1_800_000_000_000;

fn marker(status: Value, updated_at: i64, device_id: &str) -> Value {
    json!({"status": status, "updated_at": updated_at, "device_id": device_id})
}

fn record(rating: u8, updated_at: i64, badge: Option<Value>) -> Value {
    let mut row = json!({"kind":"asset", "asset_id":ASSET, "updated_at":updated_at,
    "device_id":ALPHA, "data":{
        "size_bytes":"100", "rating":rating,
        "fingerprint":format!("fp1:{}", "a".repeat(64)),
        "extra_json":{"x-plugin":{"opaque":"keep"}}
    }});
    if let Some(badge) = badge {
        row["data"]["extra_json"][KEY] = badge;
    }
    row
}

fn merge(db: &AppDb, archive: &Path, row: Value) -> MergeReport {
    let snapshot = json!({"schema_version":1, "library_id":LIBRARY, "device_id":ALPHA,
        "snapshot_id":SNAPSHOT, "records":[row]});
    merge_metadata_snapshot(
        db,
        LIBRARY,
        &serde_json::to_vec(&snapshot).unwrap(),
        archive,
        NOW,
    )
    .unwrap()
}

fn stored(db: &AppDb) -> (u8, Option<CopyrightStatus>, i64) {
    db.writer()
        .execute(|conn| {
            conn.query_row(
                "SELECT rating,copyright_status,updated_at FROM assets WHERE asset_id=?1",
                [ASSET],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
        })
        .unwrap()
}

fn export(db: &AppDb, path: &Path) -> Vec<u8> {
    export_metadata_snapshot(db, LIBRARY, ALPHA, SNAPSHOT, path).unwrap();
    fs::read(path).unwrap()
}

#[test]
fn legacy_rating_edit_preserves_badge_and_newer_clear_survives_round_trip() {
    use CopyrightStatus::LicensedWithCert;

    let temp = tempfile::Builder::new()
        .prefix("clipex-badge-")
        .tempdir()
        .unwrap();
    let left = AppDb::open(&temp.path().join("left.db")).unwrap();
    let right = AppDb::open(&temp.path().join("right.db")).unwrap();
    let archive = temp.path().join("archive");
    let mut set = marker(json!("licensed_with_cert"), NOW - 4, ALPHA);
    set["future_extension"] = json!({"color":"indigo"});
    merge(&left, &archive, record(1, NOW - 3, Some(set.clone())));
    assert_eq!(stored(&left), (1, Some(LicensedWithCert), NOW - 3));

    // An older binary can edit the core record without having observed the marker.
    merge(&left, &archive, record(5, NOW - 1, None));
    assert_eq!(stored(&left), (5, Some(LicensedWithCert), NOW - 1));
    let set_bytes = export(&left, &temp.path().join("set.json"));
    let set_wire: Value = serde_json::from_slice(&set_bytes).unwrap();
    let extras = &set_wire["records"][0]["data"]["extra_json"];
    assert_eq!(extras[KEY], set);
    assert_eq!(extras["x-plugin"], json!({"opaque":"keep"}));
    merge_metadata_snapshot(&right, LIBRARY, &set_bytes, &archive, NOW).unwrap();
    assert_eq!(stored(&right), (5, Some(LicensedWithCert), NOW - 1));

    // The clear has an older asset clock but its own newer badge clock.
    let clear = marker(Value::Null, NOW, BRAVO);
    let report = merge(&left, &archive, record(5, NOW - 2, Some(clear.clone())));
    assert_eq!((report.applied, report.conflicts), (1, 0));
    assert_eq!(stored(&left), (5, None, NOW - 1));
    let clear_bytes = export(&left, &temp.path().join("clear.json"));
    let clear_wire: Value = serde_json::from_slice(&clear_bytes).unwrap();
    assert_eq!(clear_wire["records"][0]["data"]["extra_json"][KEY], clear);
    merge_metadata_snapshot(&right, LIBRARY, &clear_bytes, &archive, NOW).unwrap();
    assert_eq!(stored(&right), (5, None, NOW - 1));
    for bytes in [&set_bytes, &clear_bytes] {
        let report = merge_metadata_snapshot(&right, LIBRARY, bytes, &archive, NOW).unwrap();
        assert_eq!(
            (report.applied, report.unchanged, report.conflicts),
            (0, 1, 0)
        );
    }
    assert_eq!(stored(&right), (5, None, NOW - 1));
}

#[test]
fn malformed_badge_isolated_from_valid_core_update() {
    let temp = tempfile::Builder::new()
        .prefix("clipex-badge-")
        .tempdir()
        .unwrap();
    let db = AppDb::open(&temp.path().join("library.db")).unwrap();
    let archive = temp.path().join("archive");
    merge(
        &db,
        &archive,
        record(1, NOW - 10, Some(marker(json!("copyrighted"), NOW, ALPHA))),
    );
    let mut private = marker(Value::Null, NOW + 1, BRAVO);
    private["private"] = json!("C:\\private\\source.wav");
    let mut oversized = marker(Value::Null, NOW + 1, BRAVO);
    oversized["padding"] = json!("a".repeat(4096));
    let invalid = [
        marker(json!("invalid"), NOW + 1, BRAVO),
        marker(Value::Null, NOW + 300_001, BRAVO),
        marker(Value::Null, NOW + 1, "not-a-uuid"),
        json!({"updated_at": NOW + 1, "device_id": BRAVO}),
        private,
        oversized,
    ];
    for (index, bad) in invalid.into_iter().enumerate() {
        let rating = if index % 2 == 0 { 4 } else { 5 };
        let clock = NOW - 9 + index as i64;
        assert_eq!(
            merge(&db, &archive, record(rating, clock, Some(bad))).applied,
            1
        );
        assert_eq!(
            stored(&db),
            (rating, Some(CopyrightStatus::Copyrighted), clock)
        );
    }
}

#[test]
fn conflicting_badge_versions_converge_without_core_archives() {
    let temp = tempfile::Builder::new()
        .prefix("clipex-badge-")
        .tempdir()
        .unwrap();
    let older_device = marker(json!("copyrighted"), NOW, ALPHA);
    let newer_device = marker(json!("non_commercial"), NOW, BRAVO);
    let fork = marker(json!("unknown_pending"), NOW, BRAVO);
    let all = [older_device, newer_device, fork];
    for (index, order) in [[0, 1, 2], [2, 1, 0], [1, 0, 2]].into_iter().enumerate() {
        let db = AppDb::open(&temp.path().join(format!("library-{index}.db"))).unwrap();
        let archive = temp.path().join(format!("archive-{index}"));
        for selected in order {
            let report = merge(&db, &archive, record(3, NOW, Some(all[selected].clone())));
            assert_eq!(report.conflicts, 0);
        }
        assert_eq!(stored(&db), (3, Some(CopyrightStatus::UnknownPending), NOW));
        assert!(!archive.exists());
    }
}
