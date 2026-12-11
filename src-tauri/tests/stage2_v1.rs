// 职责：验证阶段 2 对既有 v1 SQLite 数据库副本的兼容。
// 输入：临时扫描库、旧协议直接写入的备注与数据库文件副本。
// 输出：重开、外键、FTS 与失败回滚后版本不变的断言。
#[path = "support/stage1.rs"]
mod fixture;

use clipex_lib::{
    db::connection::open_writer,
    models::{AssetCardQuery, NoteSaveResult, NoteWriteResult},
    state::AppState,
};
use fixture::Library;
use std::fs;

#[test]
fn reopen_populated_v1_copy_preserves_constraints_trigger_and_failed_write_version() {
    let fixture = Library::new();
    fs::write(fixture.root.join("other.txt"), "old fixture").unwrap();
    assert_eq!(fixture.scan(false).indexed, 1);
    let id = fixture.card("other.txt").asset_id;
    let db_path = fixture.state.db.path().to_owned();
    let copy_dir = tempfile::tempdir().unwrap();
    let copy = copy_dir.path().join("library.db");
    let device = fixture.state.device_id.clone();
    // Populate as STEP 05-C (v1 tables and triggers only, no new service calls).
    let id_copy = id.clone();
    let actor = device.clone();
    fixture
        .state
        .db
        .writer()
        .execute(move |c| {
            c.execute(
                "INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES(?1,'旧版词',7,?2)",
                [&id_copy, &actor],
            )
        })
        .unwrap();
    drop(fixture.state); // close both connections so the committed WAL is checkpointed before copy
    fs::copy(db_path, &copy).unwrap();
    {
        // Remove v2–v7 additions from the copy to simulate an installed v1 database.
        let conn = open_writer(&copy).unwrap();
        conn.execute_batch(
            "ALTER TABLE locations DROP COLUMN fast_rebind_state;
             DROP TRIGGER locations_first_import;
             ALTER TABLE locations DROP COLUMN file_created;
             ALTER TABLE assets DROP COLUMN copyright_status;
             ALTER TABLE assets DROP COLUMN imported_at;
             DROP TABLE asset_ai; DROP TABLE asset_ai_fts; DROP TABLE asset_rights;
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let state = AppState::open(copy_dir.path().to_owned(), None).unwrap();
    assert_eq!(state.db.migration().applied, vec![2, 3, 4, 5, 6, 7]);
    assert_eq!(state.db.health().unwrap().user_version, 7);
    assert!(state.db.health().unwrap().foreign_keys);
    assert_eq!(state.db.get_asset_detail(&id).unwrap().note_body, "旧版词");
    let query = |s: &str| AssetCardQuery {
        search_text: Some(s.into()),
        limit: 1,
        ..Default::default()
    };
    assert_eq!(state.db.list_asset_cards(query("旧版词")).unwrap().total, 1);
    assert!(matches!(
        state
            .db
            .upsert_note(&id, "新版词".into(), Some(7), &device)
            .unwrap(),
        NoteWriteResult::Saved(NoteSaveResult { has_note: true, updated_at }) if updated_at > 7
    ));
    let id_copy = id.clone();
    assert!(state
        .db
        .writer()
        .execute(move |c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute(
                "UPDATE notes SET body='回滚词' WHERE asset_id=?1",
                [&id_copy],
            )?;
            tx.execute(
                "INSERT INTO asset_tags(asset_id,tag) VALUES(?1,'FK rejection')",
                [&id_copy],
            )?;
            tx.commit()
        })
        .is_err());
    assert_eq!(state.db.health().unwrap().user_version, 7);
    for (term, total) in [("旧版词", 0), ("新版词", 1), ("回滚词", 0)] {
        assert_eq!(state.db.list_asset_cards(query(term)).unwrap().total, total);
    }
    state
        .db
        .writer()
        .execute(|c| {
            c.execute(
                "INSERT INTO note_fts(note_fts,rank) VALUES('integrity-check',1)",
                [],
            )
        })
        .unwrap();
}
