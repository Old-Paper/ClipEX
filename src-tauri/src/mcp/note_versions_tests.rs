// 职责：验证 MCP 备注写入、撤销和写前日志恢复时的版本语义。
// 输入：临时目录中的真实迁移库、合成素材与中断前的事务状态。
// 输出：ABA 冲突、墓碑及只接受精确新版本的恢复断言。
use super::{json, Fixture, Value};
use crate::mcp::undo::{Change, Journal};
use crate::models::NoteWriteResult;
use rusqlite::TransactionBehavior;
use uuid::Uuid;

fn write_note(f: &Fixture, body: &str) -> Value {
    f.call(
        "clipex_batch_update_assets",
        json!({"items":[{"asset_id":f.ids[0],"note":body}]}),
    )
}

#[test]
fn note_undos_advance_version_and_keep_an_empty_tombstone() {
    let f = Fixture::new();
    let id = &f.ids[0];
    let detail = || f.engine.db.get_asset_detail(id).unwrap();
    let device = Uuid::new_v4().to_string();
    assert_eq!(detail().note_updated_at, None);

    let created = write_note(&f, "first");
    let created_version = detail().note_updated_at.unwrap();
    assert_eq!(f.undo(&created)["undone"], true);
    let tombstone = detail();
    assert!(tombstone.note_body.is_empty());
    assert!(!tombstone.card.has_note);
    assert!(tombstone.note_updated_at.unwrap() > created_version);
    assert!(matches!(
        f.engine.db.upsert_note(id, "stale".into(), None, &device).unwrap(),
        NoteWriteResult::Conflict { body, updated_at }
            if body.is_empty() && updated_at == tombstone.note_updated_at
    ));

    write_note(&f, "original");
    let original = detail();
    let edited = write_note(&f, "edited");
    let edited_version = detail().note_updated_at;
    assert_eq!(f.undo(&edited)["undone"], true);
    let restored = detail();
    assert_eq!(restored.note_body, "original");
    assert!(restored.note_updated_at > edited_version);
    assert!(matches!(
        f.engine.db.upsert_note(id, "stale".into(), original.note_updated_at, &device).unwrap(),
        NoteWriteResult::Conflict { body, updated_at }
            if body == "original" && updated_at == restored.note_updated_at
    ));
}

#[test]
fn note_undo_recovers_both_sides_of_sql_commit() {
    for should_commit in [false, true] {
        let f = Fixture::new();
        let result = write_note(&f, "transient");
        let batch_id = result["batch_id"].as_str().unwrap().to_owned();
        let data = f.engine.data.clone();
        let online = vec![f.root.clone()];
        let version = f
            .engine
            .db
            .get_asset_detail(&f.ids[0])
            .unwrap()
            .note_updated_at;
        f.engine
            .db
            .writer()
            .execute(move |conn| {
                let device = Uuid::new_v4().to_string();
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let mut journal = Journal::load(&data).unwrap();
                let mut batch = journal
                    .checked_undo(&tx, &data, &online, &batch_id)
                    .unwrap();
                let Change::Files(change) = &mut batch.change else {
                    panic!("expected file metadata batch");
                };
                change.prepare_undo_notes(&tx, &device).unwrap();
                journal.stage(&data, batch.clone(), true).unwrap();
                if should_commit {
                    let applied = batch
                        .change
                        .apply(&tx, &data, true, &online, &device)
                        .unwrap();
                    tx.commit()?;
                    applied.unwrap().commit();
                } else {
                    tx.rollback()?;
                }
                // Leave the staged journal on disk as if publication had been interrupted.
                let recovery = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let mut journal = Journal::load(&data).unwrap();
                journal.recover(&recovery, &data, &online).unwrap();
                recovery.commit()?;
                assert_eq!(journal.views()[0].undone, should_commit);
                Ok(())
            })
            .unwrap();
        let note = f.engine.db.get_asset_detail(&f.ids[0]).unwrap();
        if should_commit {
            assert!(note.note_body.is_empty());
            assert!(note.note_updated_at > version);
        } else {
            assert_eq!(note.note_body, "transient");
            assert_eq!(note.note_updated_at, version);
        }
    }
}
