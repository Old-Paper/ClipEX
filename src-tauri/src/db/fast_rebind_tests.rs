// 职责：验证快扫配对保留旧编辑且不会吞掉新编辑或重复内容。
// 输入：有外键的独立内存 SQLite、已核对指纹和完成状态。
// 输出：配对、拒绝及引用完整性断言。
use super::*;
use crate::db::migrate::run_migrations;

fn setup() -> (Connection, String) {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    run_migrations(&mut conn).unwrap();
    let fp = format!("fp1:{}", "a".repeat(64));
    conn.execute_batch("INSERT INTO roots VALUES('root','/root','/root');")
        .unwrap();
    for (id, digest, missing) in [("old", fp.as_str(), 1), ("new", PENDING_FINGERPRINT, 0)] {
        conn.execute(
            "INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
            VALUES(?1,5,?2,0,'test')",
            params![id, digest],
        )
        .unwrap();
        conn.execute("INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,missing,fast_rebind_state)
            VALUES(?1,'root',?1,?1,0,?1,?2,1)", params![id,missing]).unwrap();
        conn.execute(
            "INSERT INTO media_meta(asset_id,media_type,ext,indexed_at)
            VALUES(?1,'other','txt',1)",
            [id],
        )
        .unwrap();
    }
    conn.execute_batch(
        "INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES('old','saved',1,'test');",
    )
    .unwrap();
    (conn, fp)
}

#[test]
fn unique_verified_candidate_retains_previous_uuid_and_edit() {
    let (mut conn, fp) = setup();
    let tx = conn.transaction().unwrap();
    assert_eq!(
        try_rebind(&tx, "new", "root", 5, &fp).unwrap().as_deref(),
        Some("old")
    );
    tx.commit().unwrap();
    let row: (String, String, bool) = conn.query_row(
        "SELECT l.path_key,n.body,l.missing FROM locations l JOIN notes n USING(asset_id) WHERE l.asset_id='old'", [],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
    ).unwrap();
    assert_eq!(row, ("new".into(), "saved".into(), false));
    assert!(conn
        .query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
        .optional()
        .unwrap()
        .is_none());
}

#[test]
fn pending_unproven_touched_hidden_and_duplicate_candidates_do_not_rebind() {
    let (mut conn, fp) = setup();
    for sql in [
        "UPDATE locations SET fast_rebind_state=0 WHERE asset_id='new';",
        "UPDATE locations SET fast_rebind_state=2 WHERE asset_id='old';",
        "UPDATE assets SET rating=5 WHERE asset_id='new';",
        "INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
            SELECT 'another',size_bytes,fingerprint,updated_at,device_id FROM assets WHERE asset_id='old';",
    ] {
        let tx = conn.transaction().unwrap();
        tx.execute_batch(sql).unwrap();
        assert_eq!(try_rebind(&tx, "new", "root", 5, &fp).unwrap(), None, "{sql}");
    }
    let tx = conn.transaction().unwrap();
    assert_eq!(
        try_rebind(&tx, "new", "root", 5, PENDING_FINGERPRINT).unwrap(),
        None
    );
}
