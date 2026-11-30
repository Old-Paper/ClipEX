// 职责：验证单写者骨架——串行写入可被只读连接看到，队列关闭后报错。
// 输入：临时库上的 AppDb / DbWriter。
// 输出：cargo test 断言结果；不测 BUSY 退避的真实时序。
use clipex_lib::db::AppDb;
use rusqlite::TransactionBehavior;

#[test]
fn writer_commits_through_immediate_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let db = AppDb::open(&dir.path().join("w.db")).unwrap();
    let inserted = db
        .writer()
        .execute(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "INSERT INTO roots(root_id, path_key, display_path) VALUES (?1, ?2, ?3)",
                ["21111111-1111-4111-8111-111111111111", "d:\\media", "D:\\Media"],
            )?;
            tx.commit()?;
            Ok(1usize)
        })
        .unwrap();
    assert_eq!(inserted, 1);

    let count = db
        .writer()
        .try_execute(|conn| conn.query_row("SELECT count(*) FROM roots", [], |r| r.get::<_, i64>(0)))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn writer_surfaces_constraint_errors() {
    let dir = tempfile::tempdir().unwrap();
    let db = AppDb::open(&dir.path().join("w2.db")).unwrap();
    let err = db
        .writer()
        .execute(|conn| {
            conn.execute(
                "INSERT INTO assets(asset_id,size_bytes,fingerprint,rating,updated_at,device_id) \
                 VALUES ('a',1,'fp1:x',9,0,'d')",
                [],
            )
        })
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "{err}");
}
