// 职责：逐一验证公开写工具的授权、预览、实际写入及撤销。
// 输入：带有证书和已有元数据的合成库与裸素材。
// 输出：业务行、时钟、目录和批次日志的精确差异断言。
use super::{
    snapshot::Snapshot, Case, Registry, AI, DELETE, FOLDERS, MERGE, MOVE, RECENT, RIGHTS, TAG, UNDO,
    UPDATE,
};
use crate::fixture::{Client, CERT};
use rusqlite::types::Value as Sql;
use serde_json::{json, Value};

fn operations(case: &Case) -> [(&'static str, Value, u64); 6] {
    let f = &case.f;
    [
        (
            TAG,
            json!({"asset_ids":[f.first],"add_tags":["matrix-added"],"remove_tags":["scary"]}),
            1,
        ),
        (
            UPDATE,
            json!({"items":[{"asset_id":f.first,"new_name":"matrix-renamed.mp3","rating":5,"note":"append text","note_mode":"append"}]}),
            1,
        ),
        (
            MOVE,
            json!({"asset_ids":[f.first],"target_rel_dir":"matrix-new/destination","create_dir_if_missing":true}),
            1,
        ),
        (
            MERGE,
            json!({"mode":"merge","source_tags":["scary","creepy","thriller"],"target_tag":"matrix-merge"}),
            3,
        ),
        (
            RIGHTS,
            json!({"items":[{"asset_id":case.bare,"author":"Matrix Author"}]}),
            1,
        ),
        (
            FOLDERS,
            json!({"op":"create","root_id":f.root_id,"relative_path":"matrix-folder/child"}),
            2,
        ),
    ]
}

pub(crate) fn run(reg: &mut Registry) {
    // Six reversible cases consume exactly 24 writes. Isolate their service from safety cases.
    {
        let case = Case::new();
        let c = case.connect(reg, true);
        for (name, args, affected) in operations(&case) {
            reversible(reg, &case, &c, name, args, affected);
        }
    }

    let case = Case::new();
    case.configure_ai();
    let cases = operations(&case);
    let enabled = case.connect(reg, true);
    let setup = reg.ok(&enabled, TAG, cases[0].1.clone());
    let undo = json!({"batch_id":setup["batch_id"]});
    let ai = json!({"asset_ids":[case.bare]});
    let delete = json!({"asset_ids":[case.bare],"to_trash":false});
    let disabled = case.connect(reg, false);
    for (name, args) in
        cases
            .iter()
            .map(|(n, a, _)| (*n, a))
            .chain([(AI, &ai), (UNDO, &undo), (DELETE, &delete)])
    {
        let before = Snapshot::capture(&case);
        reg.denied_rpc(&disabled, name, args.clone(), -32001, "mcp_write_disabled");
        reg.denied_rpc(&disabled, name, dry(args), -32001, "mcp_write_disabled");
        before.same(&case);
    }
    let c = case.connect(reg, true);
    let before_setup_undo = Snapshot::capture(&case);
    assert_eq!(reg.ok(&c, UNDO, dry(&undo))["dry_run"], true);
    before_setup_undo.same(&case);
    assert_eq!(reg.ok(&c, UNDO, undo)["undone"], true);
    let before_ai = Snapshot::capture(&case);
    assert_eq!(
        reg.ok(&c, AI, dry(&ai)),
        json!({"dry_run":true,"batch_id":null,"affected_count":1,"queued":1,"skipped":0,"skipped_assets":[]})
    );
    before_ai.same(&case);

    rights_and_folder_safety(reg, &case, &c);
    move_preserves_user_content(reg, &case, &c);
    delete_is_not_undoable(reg, &case, &c, delete);
}

fn delete_is_not_undoable(reg: &mut Registry, case: &Case, c: &Client, args: Value) {
    let before = Snapshot::capture(case);
    let preview = reg.ok(c, DELETE, dry(&args));
    assert_eq!(preview["affected_count"], 1);
    assert_eq!(preview["items"][0]["status"], "would_delete");
    assert_eq!(preview["items"][0]["index_removed"], false);
    before.same(case);

    let removed = reg.ok(c, DELETE, args);
    assert_eq!(removed["deleted_count"], 1);
    assert_eq!(removed["index_removed_count"], 1);
    assert_eq!(removed["items"][0]["asset_id"], case.bare);
    assert!(removed["batch_id"].is_null());
    assert!(!case.f.library.join("bare/matrix.mp3").exists());
    assert!(case.f.db.get_asset_detail(&case.bare).is_err());
    assert_eq!(Snapshot::capture(case).journal, before.journal);
}

fn dry(args: &Value) -> Value {
    let mut args = args.clone();
    args["dry_run"] = json!(true);
    args
}

fn reversible(reg: &mut Registry, case: &Case, c: &Client, name: &str, args: Value, affected: u64) {
    let before = Snapshot::capture(case);
    let preview = reg.ok(c, name, dry(&args));
    assert_eq!(preview["dry_run"], true, "{name}");
    assert_eq!(preview["affected_count"], affected, "{name}: {preview}");
    assert!(preview["batch_id"].is_null());
    before.same(case);

    let applied = reg.ok(c, name, args);
    assert_eq!(applied["affected_count"], affected, "{name}: {applied}");
    let batch = applied["batch_id"].as_str().unwrap();
    assert!(!batch.is_empty());
    let after_apply = Snapshot::capture(case);
    assert!(
        before.db != after_apply.db || before.tree != after_apply.tree,
        "{name} did not mutate"
    );
    assert_ne!(before.journal, after_apply.journal);
    let undo = json!({"batch_id":batch});
    let preview = reg.ok(c, UNDO, dry(&undo));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["undone"], false);
    assert_eq!(preview["batch_id"], batch);
    after_apply.same(case);
    let undone = reg.ok(c, UNDO, undo);
    assert_eq!(undone["batch_id"], batch);
    assert_eq!(undone["undone"], true);
    let after = Snapshot::capture(case);
    assert_eq!(
        before.tree, after.tree,
        "{name} changed original paths or bytes after undo"
    );
    assert_eq!(before.queue, after.queue);
    assert_ne!(after_apply.journal, after.journal);
    let recent = reg.ok(c, RECENT, json!({}));
    assert_eq!(recent["items"][0]["batch_id"], batch);
    assert_eq!(recent["items"][0]["undone"], true);
    assert_restored(name, before, &after_apply, after);
}

fn assert_restored(name: &str, before: Snapshot, applied: &Snapshot, mut after: Snapshot) {
    if name == UPDATE {
        // Undo is a new note edit, not a replay of its old optimistic-lock version.
        for (index, row) in after.db.get_mut("notes").unwrap().iter_mut().enumerate() {
            let prior = &before.db["notes"][index];
            let written = &applied.db["notes"][index];
            assert_eq!(&row[..2], &written[..2]);
            if written[2] != prior[2] {
                let (Sql::Integer(restored), Sql::Integer(applied)) = (&row[3], &written[3]) else {
                    panic!("expected integer note versions");
                };
                assert!(restored > applied);
                assert_eq!(row[4], written[4]);
                row[3] = prior[3].clone();
                row[4] = prior[4].clone();
            }
        }
    }
    for (table, rows) in &before.db {
        // FTS5 appends and merges immutable index segments. Its exact posting list is
        // compared via temp.note_terms; the packed segment layout is not user state.
        if name == UPDATE && matches!(table.as_str(), "note_fts_data" | "note_fts_idx") {
            continue;
        }
        assert!(
            rows == &after.db[table],
            "{name}: undo differed in table {table}; before count {}, after count {}",
            rows.len(),
            after.db[table].len()
        );
    }
    assert_eq!(before.db.len(), after.db.len());
}

fn move_preserves_user_content(reg: &mut Registry, case: &Case, c: &Client) {
    let f = &case.f;
    let existing = f.library.join("existing");
    std::fs::create_dir(&existing).unwrap();
    let before = Snapshot::capture(case);
    let moved = reg.ok(c, MOVE, json!({"asset_ids":[f.first],"target_rel_dir":"existing/created","create_dir_if_missing":true}));
    let extra = existing.join("created/user-file.txt");
    std::fs::write(&extra, b"user file").unwrap();
    let contaminated = Snapshot::capture(case);
    let undo = json!({"batch_id":moved["batch_id"]});
    reg.denied(c, UNDO, dry(&undo), "mcp_move_dir_not_empty");
    reg.denied(c, UNDO, undo.clone(), "mcp_move_dir_not_empty");
    contaminated.same(case);
    let saved = existing.join("user-file.txt");
    std::fs::rename(extra, &saved).unwrap();
    assert_eq!(reg.ok(c, UNDO, undo)["undone"], true);
    let mut after = Snapshot::capture(case);
    assert_eq!(
        after
            .tree
            .remove(std::path::Path::new("existing/user-file.txt")),
        Some(Some(b"user file".to_vec()))
    );
    assert_eq!(before.tree, after.tree);
    before.same_db(&after);
}

fn rights_and_folder_safety(reg: &mut Registry, case: &Case, c: &Client) {
    let f = &case.f;
    let before = Snapshot::capture(case);
    let rights = f.db.get_asset_rights(&f.first).unwrap().unwrap();
    assert_eq!(rights.certificate_text.as_bytes(), CERT.as_bytes());
    let attempt = json!({"items":[{"asset_id":f.first,"author":"not original","source_platform":"not original","source_url":"https://example.com/other","rights_status":"non_commercial"}]});
    let preview = reg.ok(c, RIGHTS, dry(&attempt));
    assert_eq!(preview["affected_count"], 0);
    let result = reg.ok(c, RIGHTS, attempt);
    assert_eq!(result["affected_count"], 0);
    let skipped = result["skipped_fields"].as_array().unwrap();
    assert_eq!(skipped.len(), 4);
    assert!(skipped.iter().all(|s| s["reason"] == "already_populated"));
    let after = f.db.get_asset_rights(&f.first).unwrap().unwrap();
    assert_eq!(after.certificate_text.as_bytes(), CERT.as_bytes());
    before.same(case);
    for path in [
        "../outside".into(),
        "/outside".into(),
        "Q:\\matrix-outside".into(),
        f.library.to_string_lossy().into_owned(),
    ] {
        reg.denied_rpc(
            c,
            FOLDERS,
            json!({"op":"create","root_id":f.root_id,"relative_path":path}),
            -32602,
            "invalid_folder_path",
        );
        before.same(case);
    }
    reg.denied(
        c,
        FOLDERS,
        json!({"op":"remove_empty","root_id":f.root_id,"relative_path":"未分类"}),
        "mcp_folder_not_empty",
    );
    before.same(case);
}
