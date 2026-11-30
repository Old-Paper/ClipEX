// 职责：验证目录排序元数据向后兼容、安全裁剪和跨设备收敛。
// 输入：临时应用库、合成旧版及 v1 快照、实际 Windows Rclone 本地别名。
// 输出：便携快照、正式挂载顺序、增量冲突和重复拉取的回归断言。
#![cfg(all(windows, debug_assertions))]

#[path = "support/stage3_folder_order_fixture.rs"]
mod fixture;

use std::fs;

use clipex_lib::{folders::mount_root, sync::merge::merge_metadata_snapshot};
use fixture::{
    children, create_media, device, envelope, group, now_ms, order_path, Pair, ALPHA, BRAVO,
    CHARLIE, LIBRARY, MIRROR, NESTED,
};
use serde_json::{json, Value};

const SNAPSHOT: &str = "23333333-3333-4333-8333-333333333333";
const ASSET: &str = "24444444-4444-4444-8444-444444444444";

#[test]
fn legacy_order_file_and_v1_snapshot_without_folder_orders_still_work() {
    let temp = tempfile::tempdir().unwrap();
    let state = device(&temp.path().join("private"), ALPHA);
    let media = temp.path().join("source");
    create_media(&media);
    let root = mount_root(&state, &media).unwrap().root_id;
    let legacy = json!({"version":1,"roots":{(root.clone()):{"":{"bravo":-0.00000001,"alpha":1}}},
        "x-local-extension":{"preserve":[true,"extension"]}});
    let order = order_path(&state);
    fs::write(&order, serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert_eq!(children(&state, &root, ""), ["bravo", "alpha"]);

    let mut snapshot = envelope(BRAVO, SNAPSHOT);
    let clock = now_ms();
    snapshot["records"] = json!([{"kind":"asset","asset_id":ASSET,"updated_at":clock,
        "device_id":BRAVO,"data":{"size_bytes":"64","rating":4,
        "fingerprint":format!("fp1:{}", "a".repeat(64))}}]);
    let report = merge_metadata_snapshot(
        &state.db,
        LIBRARY,
        &serde_json::to_vec(&snapshot).unwrap(),
        &temp.path().join("conflicts"),
        clock,
    )
    .unwrap();
    assert_eq!(report.applied, 1);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(order).unwrap()).unwrap(),
        legacy
    );
    assert_eq!(children(&state, &root, ""), ["bravo", "alpha"]);
}

#[test]
fn snapshot_excludes_local_ids_paths_and_unmapped_roots_and_filters_bad_entries() {
    let pair = Pair::new();
    let unselected = pair
        .restored
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("unselected-root");
    create_media(&unselected);
    let unselected_id = mount_root(&pair.a, &unselected).unwrap().root_id;
    pair.seed_a(json!({
        (pair.a_root.clone()):{"":{"bravo":-2.5e-8,"alpha":-1.25e-8}},
        (unselected_id.clone()):{"":{"never-export-unmapped-order":-3}}
    }));
    pair.backup();
    let snapshot = pair.backup_snapshot();
    for secret in [
        pair.a_root.as_str(),
        unselected_id.as_str(),
        "private-source-parent",
        "private-restore-parent",
        "never-export-unmapped-order",
        "unselected-root",
        "sample.png",
        "folder_order.json",
    ] {
        assert!(
            !snapshot.contains(secret),
            "private data in snapshot: {secret}"
        );
    }
    let parsed: Value = serde_json::from_str(&snapshot).unwrap();
    let groups = parsed["folder_orders"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["mirror_dir_name"], MIRROR);
    assert_eq!(groups[0]["parent_rel_path"], "");
    assert_eq!(groups[0]["entries"].as_array().unwrap().len(), 2);

    let mut group = group("", now_ms(), CHARLIE, &[("alpha", -1.0), ("bravo", 4321.0)]);
    let entries = group["entries"].as_array_mut().unwrap();
    entries.extend([
        json!({"name":"../sentinel-escape","seq":-9}),
        json!({"name":"C:/sentinel-drive","seq":-9}),
        json!({"name":"bad/sentinel-separator","seq":-9}),
        json!({"name":"sentinel-nonfinite","seq":4321.0}),
        json!({"name":"sentinel-nan","seq":"NaN"}),
    ]);
    // Replace only the numeric value of each designated entry with a valid JSON overflow.
    let text = group.to_string().replace("4321.0", "1e999");
    let mut escaped_parent = group_for_bad_parent();
    escaped_parent["parent_rel_path"] = json!("../sentinel-parent");
    pair.commit_raw(CHARLIE, |snapshot| {
        let base = snapshot.to_string();
        format!(
            "{},\"folder_orders\":[{},{}]}}",
            base.trim_end_matches('}'),
            text,
            escaped_parent
        )
    });
    pair.restore();
    let root = pair.mount_restored();
    assert_eq!(children(&pair.b, &root, ""), ["alpha", "bravo"]);
    let persisted = fs::read_to_string(order_path(&pair.b)).unwrap();
    for rejected in [
        "sentinel-escape",
        "sentinel-drive",
        "sentinel-separator",
        "sentinel-nonfinite",
        "sentinel-nan",
        "sentinel-parent",
    ] {
        assert!(
            !persisted.contains(rejected),
            "invalid entry survived: {rejected}"
        );
    }
    let order: Value = serde_json::from_str(&persisted).unwrap();
    assert_eq!(order["roots"][root.as_str()][""], json!({"alpha":-1.0}));
}

fn group_for_bad_parent() -> Value {
    group("", now_ms(), CHARLIE, &[("alpha", -70.0)])
}

#[test]
fn newer_revision_wins_per_parent_and_equal_time_uses_device_id() {
    let pair = Pair::new();
    pair.backup();
    let clock = now_ms() - 100;
    pair.commit(
        ALPHA,
        vec![
            group("", clock + 1, ALPHA, &[("bravo", -1.0), ("alpha", 0.0)]),
            group(NESTED, clock, ALPHA, &[("first", -1.0), ("second", 0.0)]),
        ],
    );
    pair.commit(
        CHARLIE,
        vec![
            group("", clock, CHARLIE, &[("alpha", -1.0), ("bravo", 0.0)]),
            group(NESTED, clock, CHARLIE, &[("second", -1.0), ("first", 0.0)]),
        ],
    );
    pair.restore();
    let root = pair.mount_restored();
    assert_eq!(children(&pair.b, &root, ""), ["bravo", "alpha"]);
    assert_eq!(children(&pair.b, &root, NESTED), ["second", "first"]);
}

#[test]
fn real_backup_restore_mount_preserves_tiny_negative_and_nested_order() {
    let pair = Pair::new();
    pair.seed_a(json!({(pair.a_root.clone()):{
        "":{"bravo":-0.00000002,"alpha":-0.00000001},
        (NESTED):{"second":-0.000000004,"first":-0.000000002}
    }}));
    pair.backup();
    pair.restore();
    assert!(clipex_lib::folders::list_folders(&pair.b, None)
        .unwrap()
        .is_empty());
    assert_eq!(
        fs::read(pair.restored.join("bravo/sample.png")).unwrap(),
        b"synthetic media bytes"
    );
    let root = pair.mount_restored();
    assert_eq!(children(&pair.b, &root, ""), ["bravo", "alpha"]);
    assert_eq!(children(&pair.b, &root, NESTED), ["second", "first"]);
    for parent in ["", NESTED] {
        assert_eq!(
            children(&pair.b, &root, parent),
            children(&pair.a, &pair.a_root, parent)
        );
    }
    let source: Value = serde_json::from_slice(&fs::read(order_path(&pair.a)).unwrap()).unwrap();
    let local: Value = serde_json::from_slice(&fs::read(order_path(&pair.b)).unwrap()).unwrap();
    assert_eq!(
        local["roots"][root.as_str()][""]["bravo"],
        json!(-0.00000002)
    );
    assert_eq!(
        local["roots"][root.as_str()][NESTED]["second"],
        json!(-0.000000004)
    );
    assert_eq!(local["roots"][&root], source["roots"][&pair.a_root]);
    assert!(local["roots"].get(pair.a_root.as_str()).is_none());
    assert!(local
        .get("pending_by_mirror")
        .is_none_or(|value| value.as_object().unwrap().is_empty()));
}

#[test]
fn mounted_incremental_pull_resolves_local_conflict_without_remount() {
    let pair = Pair::new();
    pair.backup();
    pair.restore();
    let root = pair.mount_restored();
    let clock = now_ms() - 100;
    fs::write(
        order_path(&pair.b),
        serde_json::to_vec(&json!({"version":1,
            "roots":{(root.clone()):{
                "":{"alpha":-1.0,"bravo":0.0},
                (NESTED):{"second":-1.0,"first":0.0}}},
            "group_versions":{(root.clone()):{
                "":{"updated_at":clock,"device_id":BRAVO},
                (NESTED):{"updated_at":clock,"device_id":BRAVO}}}
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(children(&pair.b, &root, ""), ["alpha", "bravo"]);
    assert_eq!(children(&pair.b, &root, NESTED), ["second", "first"]);
    pair.commit(
        CHARLIE,
        vec![
            group("", clock + 1, CHARLIE, &[("bravo", -1.0), ("alpha", 0.0)]),
            group(
                NESTED,
                clock - 1,
                CHARLIE,
                &[("first", -1.0), ("second", 0.0)],
            ),
        ],
    );
    pair.pull();
    assert_eq!(children(&pair.b, &root, ""), ["bravo", "alpha"]);
    assert_eq!(children(&pair.b, &root, NESTED), ["second", "first"]);
}

#[test]
fn pulling_the_same_committed_revision_is_idempotent() {
    let pair = Pair::new();
    pair.backup();
    pair.restore();
    let root = pair.mount_restored();
    pair.commit(
        CHARLIE,
        vec![group("", now_ms(), CHARLIE, &[("bravo", -1.0)])],
    );
    pair.pull();
    assert_eq!(children(&pair.b, &root, ""), ["bravo", "alpha"]);
    let order = order_path(&pair.b);
    let contents = fs::read(&order).unwrap();
    let modified = fs::metadata(&order).unwrap().modified().unwrap();
    pair.pull();
    assert_eq!(fs::read(&order).unwrap(), contents);
    assert_eq!(fs::metadata(&order).unwrap().modified().unwrap(), modified);
    assert_eq!(children(&pair.b, &root, ""), ["bravo", "alpha"]);
}
