// 职责：离线验证快照边界、收敛顺序及冲突归档失败的事务回滚。
// 输入：真实迁移的临时库、固定 UUID/时钟及构造的 v1 JSON。
// 输出：便携性、FTS、幂等、版本拒绝和冲突完整性的断言。
#[path = "support/sync_merge_validation.rs"]
mod validation;
#[path = "support/sync_note_versions.rs"]
mod note_versions;

use std::{fs, path::Path};

use clipex_lib::{
    db::AppDb,
    sync::merge::{
        export_metadata_snapshot, list_sync_conflicts, merge_metadata_snapshot, MergeError,
    },
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const LIBRARY: &str = "21111111-1111-4111-8111-111111111111";
const ALPHA: &str = "22222222-2222-4222-8222-222222222222";
const BRAVO: &str = "32222222-2222-4222-8222-222222222222";
const SNAPSHOT: &str = "23333333-3333-4333-8333-333333333333";
const ASSET: &str = "24444444-4444-4444-8444-444444444444";
const OTHER: &str = "34444444-4444-4444-8444-444444444444";
const NOW: i64 = 1_800_000_000_000;

fn envelope(records: Vec<Value>) -> Value {
    json!({"schema_version":1,"library_id":LIBRARY,"device_id":ALPHA,
        "snapshot_id":SNAPSHOT,"records":records})
}

fn record(kind: &str, timestamp: i64, device: &str, data: Value) -> Value {
    json!({"kind":kind,"asset_id":ASSET,"updated_at":timestamp,"device_id":device,"data":data})
}

fn asset(timestamp: i64, device: &str) -> Value {
    record(
        "asset",
        timestamp,
        device,
        json!({"size_bytes":"9223372036854775807", "rating":4,
        "fingerprint":format!("fp1:{}", "a".repeat(64))}),
    )
}

fn note(body: &str, timestamp: i64, device: &str) -> Value {
    record("note", timestamp, device, json!({"body":body}))
}

fn labels(timestamp: i64, device: &str) -> Value {
    let colors: Vec<_> = (0..5)
        .rev()
        .map(|slot| json!({"slot":slot,"l":51.125,"a":-4,"b":12}))
        .collect();
    record(
        "labels",
        timestamp,
        device,
        json!({"tags":[" B // é ","B/é","A"],"colors":colors}),
    )
}

fn merge(
    db: &AppDb,
    dir: &Path,
    records: Vec<Value>,
) -> Result<clipex_lib::sync::merge::MergeReport, MergeError> {
    merge_metadata_snapshot(
        db,
        LIBRARY,
        &serde_json::to_vec(&envelope(records)).unwrap(),
        dir,
        NOW,
    )
}

fn export(db: &AppDb, path: &Path) -> Value {
    export_metadata_snapshot(db, LIBRARY, ALPHA, SNAPSHOT, path).unwrap();
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn round_trip_is_offline_portable_and_keeps_fts_rowid_and_triggers() {
    let temp = tempfile::tempdir().unwrap();
    let left = AppDb::open(&temp.path().join("left.db")).unwrap();
    let right = AppDb::open(&temp.path().join("right.db")).unwrap();
    let archive = temp.path().join("conflicts");
    let records = vec![
        labels(NOW, ALPHA),
        note("原始火焰文字", NOW, ALPHA),
        asset(NOW, ALPHA),
    ];
    assert_eq!(merge(&left, &archive, records).unwrap().applied, 3);
    left.writer().execute(|conn| {
        conn.execute_batch(&format!("INSERT INTO roots VALUES('{OTHER}','c:/private','C:/private');
          INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,missing) VALUES('{ASSET}','{OTHER}','secret.mp4','secret.mp4',0,'secret.mp4',0);
          INSERT INTO media_meta(asset_id,media_type,ext,indexed_at,video_codec,thumb_rel_path)
            VALUES('{ASSET}','video','mp4',0,'private-codec','private-thumb.webp');
          UPDATE notes SET extra_json='{{\"path\":\"C:/private/secret.mp4\",\"x-plugin\":{{\"new\":[true,1.25]}}}}';"))
    }).unwrap();
    let exported_path = temp.path().join("portable.json");
    let exported = export(&left, &exported_path);
    assert!(exported["exported_at"].as_i64().is_some_and(|ms| ms > 0));
    let serial = exported.to_string();
    for forbidden in [
        "private",
        "secret.mp4",
        "media_meta",
        "locations",
        "note_row",
        "thumb_rel_path",
    ] {
        assert!(!serial.contains(forbidden));
    }
    assert_eq!(
        exported["records"][0]["data"]["size_bytes"],
        "9223372036854775807"
    );
    assert_eq!(
        exported["records"][1]["data"]["extra_json"]["x-plugin"]["new"],
        json!([true, 1.25])
    );
    assert_eq!(exported["records"][2]["data"]["tags"], json!(["A", "B/é"]));
    assert_eq!(exported["records"][2]["data"]["colors"][0]["slot"], 0);
    assert!(export_metadata_snapshot(&left, LIBRARY, ALPHA, SNAPSHOT, &exported_path).is_err());
    assert_eq!(
        merge_metadata_snapshot(
            &right,
            LIBRARY,
            &fs::read(exported_path).unwrap(),
            &archive,
            NOW.max(exported["exported_at"].as_i64().unwrap())
        )
        .unwrap()
        .applied,
        3
    );
    let detail = right.get_asset_detail(ASSET).unwrap();
    assert!(detail.abs_path.is_none());
    assert_eq!(detail.note_body, "原始火焰文字");
    assert_eq!(detail.tags, ["A", "B/é"]);
    assert_eq!(detail.colors.len(), 5);
    assert_eq!(fts_hits(&right, "火焰文"), 1);
    let row_id = note_row(&right);
    let cleared = vec![
        note("", NOW + 1, BRAVO),
        record("labels", NOW + 1, BRAVO, json!({"tags":[], "colors":[]})),
    ];
    assert_eq!(merge(&right, &archive, cleared).unwrap().applied, 2);
    assert_eq!(fts_hits(&right, "火焰文"), 0);
    assert_eq!(note_row(&right), row_id);
    assert!(right.get_asset_detail(ASSET).unwrap().colors.is_empty());
    assert_eq!(list_sync_conflicts(&archive).unwrap().len(), 2);
    right
        .writer()
        .execute(|conn| {
            conn.execute_batch("INSERT INTO note_fts(note_fts,rank) VALUES('integrity-check',1);")?;
            let mut fk = conn.prepare("PRAGMA foreign_key_check")?;
            assert!(fk.query([])?.next()?.is_none());
            Ok(())
        })
        .unwrap();
}

fn note_row(db: &AppDb) -> i64 {
    db.writer()
        .execute(|conn| conn.query_row("SELECT note_row FROM notes", [], |row| row.get(0)))
        .unwrap()
}

fn fts_hits(db: &AppDb, term: &str) -> i64 {
    let term = term.to_owned();
    db.writer()
        .execute(move |conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM note_fts WHERE note_fts MATCH ?1",
                [&term],
                |row| row.get(0),
            )
        })
        .unwrap()
}

#[test]
fn hash_tie_break_converges_in_both_directions_and_archives_complete_loser_once() {
    let temp = tempfile::tempdir().unwrap();
    let values = [
        ("前一版", "{\"body\":\"前一版\",\"extra_json\":{}}"),
        ("另一版", "{\"body\":\"另一版\",\"extra_json\":{}}"),
    ];
    let hashes = values.map(|(_, canonical)| format!("{:x}", Sha256::digest(canonical.as_bytes())));
    let winner = usize::from(hashes[1] > hashes[0]);
    for index in 0..2 {
        let db = AppDb::open(&temp.path().join(format!("{index}.db"))).unwrap();
        let archive = temp.path().join(format!("archive{index}"));
        let first = note(values[index].0, NOW, ALPHA);
        let second = note(values[1 - index].0, NOW, ALPHA);
        merge(&db, &archive, vec![asset(NOW, ALPHA), first]).unwrap();
        assert_eq!(
            merge(&db, &archive, vec![second.clone()])
                .unwrap()
                .conflicts,
            1
        );
        merge(&db, &archive, vec![second]).unwrap();
        let entries = list_sync_conflicts(&archive).unwrap();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.timestamp, NOW);
        assert_eq!(entry.entity_type, "note");
        assert_eq!(entry.asset_id, ASSET);
        let archived: Value =
            serde_json::from_slice(&fs::read(archive.join(&entry.filename)).unwrap()).unwrap();
        assert_eq!(archived["library_id"], LIBRARY);
        assert_eq!(archived["data_sha256"], hashes[1 - winner]);
        assert_eq!(archived["record"]["data"]["body"], values[1 - winner].0);
        assert_eq!(archived["record"]["device_id"], ALPHA);
        assert_eq!(
            db.get_asset_detail(ASSET).unwrap().note_body,
            values[winner].0
        );
        assert_eq!(
            merge(&db, &archive, vec![note(values[winner].0, NOW, ALPHA)])
                .unwrap()
                .conflicts,
            0
        );
        assert_eq!(
            merge(&db, &archive, vec![note("作者胜出", NOW, BRAVO)])
                .unwrap()
                .applied,
            1
        );
        assert_eq!(
            merge(&db, &archive, vec![note("更晚胜出", NOW + 1, ALPHA)])
                .unwrap()
                .applied,
            1
        );
        assert_eq!(db.get_asset_detail(ASSET).unwrap().note_body, "更晚胜出");
        assert_eq!(list_sync_conflicts(&archive).unwrap().len(), 3);
    }
}

#[test]
fn archive_failure_rolls_back_the_whole_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let db = AppDb::open(&temp.path().join("library.db")).unwrap();
    let archive = temp.path().join("conflicts");
    merge(
        &db,
        &archive,
        vec![asset(NOW, ALPHA), note("保留旧备注", NOW, ALPHA)],
    )
    .unwrap();
    fs::write(&archive, b"forced archive failure").unwrap();
    let earlier_id = "14444444-4444-4444-8444-444444444444";
    let mut independent_asset = asset(NOW + 1, BRAVO);
    independent_asset["asset_id"] = json!(earlier_id);
    let report = merge(
        &db,
        &archive,
        vec![
            independent_asset,
            asset(NOW + 1, BRAVO),
            note("不要提交", NOW + 1, BRAVO),
        ],
    );
    assert!(matches!(report, Err(MergeError::Io(_))));
    assert!(db.get_asset_detail(earlier_id).is_err());
    let snapshot = export(&db, &temp.path().join("after_failure.json"));
    assert_eq!(snapshot["records"][0]["updated_at"], NOW);
    assert_eq!(snapshot["records"][1]["data"]["body"], "保留旧备注");
    assert_eq!(fts_hits(&db, "旧备注"), 1);
    assert_eq!(fts_hits(&db, "不要提"), 0);
}
