// 职责：在真实 SQLite 单写者上回归备注基线、冲突和时钟。
// 输入：独立临时库、并发编辑方、已清空备注与人工时钟边界。
// 输出：保存与冲突回执、最终正文及版本的可复现断言。
use std::{sync::Barrier, thread};

use clipex_lib::{
    db::AppDb,
    models::{NoteSaveResult, NoteWriteResult},
};
use serde_json::{json, to_value};
use tempfile::TempDir;

const ASSET: &str = "11111111-1111-4111-8111-111111111111";
const DEVICE_A: &str = "22222222-2222-4222-8222-222222222222";
const DEVICE_B: &str = "33333333-3333-4333-8333-333333333333";
const AHEAD: i64 = 4_000_000_000_000;
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

fn fixture() -> (TempDir, AppDb) {
    let temp = tempfile::tempdir().unwrap();
    let db = AppDb::open(&temp.path().join("library.db")).unwrap();
    db.writer()
        .execute(|c| {
            c.execute(
                "INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
                 VALUES(?1,1,'fingerprint',0,?2)",
                [ASSET, DEVICE_A],
            )
        })
        .unwrap();
    (temp, db)
}

fn seed(db: &AppDb, version: i64) {
    db.writer()
        .execute(move |c| {
            c.execute(
                "INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES(?1,'旧备注',?2,?3)",
                rusqlite::params![ASSET, version, DEVICE_A],
            )
        })
        .unwrap();
}

fn saved(result: NoteWriteResult) -> NoteSaveResult {
    match result {
        NoteWriteResult::Saved(saved) => saved,
        conflict => panic!("expected save, got {conflict:?}"),
    }
}

fn race_and_retry(db: &AppDb, baseline: Option<i64>) {
    let drafts = ["  A 方的完整正文\r\n第二行  ", "B 方的完整正文\n另一行"];
    let barrier = Barrier::new(2);
    let results = thread::scope(|scope| {
        let handles = [DEVICE_A, DEVICE_B]
            .into_iter()
            .zip(drafts)
            .map(|(device, draft)| {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    db.upsert_note(ASSET, draft.into(), baseline, device)
                        .unwrap()
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    let (winner, loser, first) = match results.as_slice() {
        [NoteWriteResult::Saved(first), NoteWriteResult::Conflict { .. }] => (0, 1, first),
        [NoteWriteResult::Conflict { .. }, NoteWriteResult::Saved(first)] => (1, 0, first),
        _ => panic!("expected one save and one conflict, got {results:?}"),
    };
    assert!(first.has_note);
    let conflict = NoteWriteResult::Conflict {
        body: drafts[winner].into(),
        updated_at: Some(first.updated_at),
    };
    assert_eq!(results[loser], conflict);
    let detail = db.get_asset_detail(ASSET).unwrap();
    assert_eq!(detail.note_body, drafts[winner]);
    assert_eq!(detail.note_updated_at, Some(first.updated_at));
    if let Some(baseline) = baseline {
        assert_eq!(first.updated_at, baseline + 1);
    }
    let NoteWriteResult::Conflict { updated_at, .. } = conflict else {
        unreachable!();
    };
    let retry = saved(
        db.upsert_note(
            ASSET,
            drafts[loser].into(),
            updated_at,
            [DEVICE_A, DEVICE_B][loser],
        )
        .unwrap(),
    );
    assert!(retry.updated_at > first.updated_at);
    if baseline.is_some() {
        assert_eq!(retry.updated_at, first.updated_at + 1);
    }
    let detail = db.get_asset_detail(ASSET).unwrap();
    assert_eq!(detail.note_body, drafts[loser]);
    assert_eq!(detail.note_updated_at, Some(retry.updated_at));
}

#[test]
fn competing_editors_use_one_existing_baseline_and_can_retry_from_conflict() {
    let (_temp, db) = fixture();
    // Force the current version to dominate the wall clock in both saves: no timing sleeps.
    seed(&db, AHEAD);
    race_and_retry(&db, Some(AHEAD));
}

#[test]
fn competing_creators_with_no_baseline_cannot_both_save() {
    let (_temp, db) = fixture();
    race_and_retry(&db, None);
}

#[test]
fn cleared_note_keeps_a_version_and_identical_stale_saves_are_noops() {
    let (_temp, db) = fixture();
    seed(&db, AHEAD);
    let clear = saved(
        db.upsert_note(ASSET, " \r\n\u{3000}".into(), Some(AHEAD), DEVICE_A)
            .unwrap(),
    );
    assert_eq!(clear.updated_at, AHEAD + 1);
    assert!(!clear.has_note);
    db.writer()
        .execute(|c| {
            c.execute_batch(
                "CREATE TRIGGER no_note_rewrite BEFORE UPDATE ON notes BEGIN
             SELECT RAISE(ABORT,'no-op must not rewrite the tombstone');
         END;",
            )
        })
        .unwrap();
    assert_eq!(
        db.upsert_note(ASSET, "另一方的草稿".into(), None, DEVICE_B)
            .unwrap(),
        NoteWriteResult::Conflict {
            body: String::new(),
            updated_at: Some(clear.updated_at)
        }
    );
    assert_eq!(
        saved(
            db.upsert_note(ASSET, "\t".into(), Some(AHEAD), DEVICE_B)
                .unwrap()
        ),
        clear
    );
    let detail = db.get_asset_detail(ASSET).unwrap();
    assert!(detail.note_body.is_empty());
    assert!(!detail.card.has_note);
    assert_eq!(detail.note_updated_at, Some(clear.updated_at));
}

#[test]
fn a_missing_or_exhausted_version_does_not_write() {
    let (_temp, db) = fixture();
    assert_eq!(
        db.upsert_note(ASSET, "草稿".into(), Some(AHEAD), DEVICE_A)
            .unwrap(),
        NoteWriteResult::Conflict {
            body: String::new(),
            updated_at: None
        }
    );
    assert_eq!(db.get_asset_detail(ASSET).unwrap().note_updated_at, None);
    seed(&db, MAX_SAFE_INTEGER);
    let error = db
        .upsert_note(ASSET, "草稿".into(), Some(MAX_SAFE_INTEGER), DEVICE_A)
        .unwrap_err();
    assert_eq!(error.code, "note_version_exhausted");
    let detail = db.get_asset_detail(ASSET).unwrap();
    assert_eq!(detail.note_updated_at, Some(MAX_SAFE_INTEGER));
    assert_eq!(detail.note_body, "旧备注");
}

#[test]
fn save_and_conflict_serialize_as_distinct_ipc_receipts() {
    let saved = NoteWriteResult::Saved(NoteSaveResult {
        updated_at: 3,
        has_note: true,
    });
    let conflict = NoteWriteResult::Conflict {
        body: "完整\n备注".into(),
        updated_at: Some(4),
    };
    let missing = NoteWriteResult::Conflict {
        body: String::new(),
        updated_at: None,
    };
    for (result, wire) in [
        (
            saved,
            json!({"status":"saved", "updated_at":3, "has_note":true}),
        ),
        (
            conflict,
            json!({"status":"conflict", "body":"完整\n备注", "updated_at":4}),
        ),
        (
            missing,
            json!({"status":"conflict", "body":"", "updated_at":null}),
        ),
    ] {
        assert_eq!(to_value(&result).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<NoteWriteResult>(wire).unwrap(),
            result
        );
    }
}
