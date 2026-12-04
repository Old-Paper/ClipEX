// 职责：验证快扫不读取内容、不转移编辑且不导出暂定身份。
// 输入：临时库、同路径替换样本和纯本地快照。
// 输出：卡片、历史备注、指纹和同步输出断言。
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod fixture;

use std::fs;

use clipex_lib::{
    cancel::CancelToken, media::scan_root_fast, sync::merge::export_metadata_snapshot,
};
use fixture::Library;
use uuid::Uuid;

#[test]
fn replacement_never_inherits_edits_and_pending_identity_does_not_sync() {
    let lib = Library::new();
    let source = lib.root.join("same.txt");
    let known = lib.root.join("known.txt");
    fs::write(&source, b"old").unwrap();
    fs::write(&known, b"known source").unwrap();
    lib.scan(false);
    let old = lib.card("same.txt").asset_id;
    let known_id = lib.card("known.txt").asset_id;
    lib.state
        .db
        .upsert_note(&old, "old note".into(), None, &lib.state.device_id)
        .unwrap();

    fs::write(&source, b"replacement changed size").unwrap();
    let summary = scan_root_fast(&lib.state, &lib.root_id, false, &CancelToken::new()).unwrap();
    assert!(summary.complete, "{summary:?}");
    assert_eq!(
        (
            summary.indexed,
            summary.files_hashed,
            summary.marked_missing
        ),
        (1, 0, 1)
    );
    let card = lib.card("same.txt");
    assert_ne!(old, card.asset_id);
    assert!(!card.has_note);
    assert_eq!(
        lib.state.db.get_asset_detail(&old).unwrap().note_body,
        "old note"
    );
    let id = card.asset_id;
    lib.state
        .db
        .upsert_note(&id, "pending note".into(), None, &lib.state.device_id)
        .unwrap();

    let repeated = scan_root_fast(&lib.state, &lib.root_id, false, &CancelToken::new()).unwrap();
    assert_eq!(
        (repeated.indexed, repeated.unchanged, repeated.files_hashed),
        (0, 2, 0)
    );
    assert_eq!(lib.card("same.txt").asset_id, id);

    let path = lib.state.data_dir.join("export.json");
    export_metadata_snapshot(
        &lib.state.db,
        &Uuid::new_v4().to_string(),
        &lib.state.device_id,
        &Uuid::new_v4().to_string(),
        &path,
    )
    .unwrap();
    let json = fs::read_to_string(path).unwrap();
    assert!(json.contains(&known_id));
    assert!(json.contains("old note"));
    assert!(!json.contains(&id));
    assert!(!json.contains("pending note"));
    assert!(!json.contains("\"fingerprint\":\"pending\""));
}
