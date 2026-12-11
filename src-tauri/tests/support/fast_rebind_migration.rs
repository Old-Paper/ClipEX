// 职责：验证 v6 快扫状态迁移保留 v5 的既有素材与用户整理。
// 输入：临时 v5 库中的在线、缺失位置和合成整理记录。
// 输出：DDL 回滚、缺省状态、约束及升级前后记录一致性的断言。
use super::*;
use rusqlite::ffi::{SQLITE_CONSTRAINT_CHECK, SQLITE_CONSTRAINT_FOREIGNKEY};

fn existing_rows(conn: &Connection) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT json_array(a.asset_id,a.size_bytes,a.fingerprint,a.rating,a.updated_at,
             a.device_id,a.imported_at,l.root_id,l.rel_path,l.file_name,l.file_mtime,
             l.path_key,l.missing,l.file_created,n.body,n.updated_at,n.device_id,
             ls.updated_at,ls.device_id,t.tag,c.slot,c.l,c.a,c.b,r.author_name,r.license_status)
         FROM assets a JOIN locations l USING(asset_id)
         LEFT JOIN notes n USING(asset_id) LEFT JOIN label_sets ls USING(asset_id)
         LEFT JOIN asset_tags t USING(asset_id) LEFT JOIN asset_colors c USING(asset_id)
         LEFT JOIN asset_rights r USING(asset_id) ORDER BY a.asset_id",
        )
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn v6_adds_no_rebind_evidence_to_old_rows_and_rolls_back_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v5.db");
    let mut conn = open_writer(&path).unwrap();
    assert_eq!(run_with(&mut conn, &MIGRATIONS[..5]).unwrap().to_version, 5);
    conn.execute_batch(
        "INSERT INTO roots VALUES('root','synthetic-root','synthetic-root');
         INSERT INTO assets(asset_id,size_bytes,fingerprint,rating,updated_at,device_id,imported_at)
          VALUES('live',7,'fixture',4,37,'editor',115),('missing',7,'fixture',2,38,'editor',116);
         INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,missing,file_created)
          VALUES('live','root','new/place.png','place.png',43,'new/place.png',0,114),
                ('missing','root','old/place.png','place.png',42,'old/place.png',1,NULL);
         INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES('live','手写整理备注',66,'editor');
         INSERT INTO label_sets(asset_id,updated_at,device_id) VALUES('live',67,'editor');
         INSERT INTO asset_tags VALUES('live','分类/样片');
         INSERT INTO asset_colors VALUES('live',0,42,-3,11);
         INSERT INTO asset_rights(asset_id,author_name,license_status,updated_at,device_id)
          VALUES('live','虚构作者','paid_commercial',68,'editor');",
    ).unwrap();
    let before = existing_rows(&conn);
    assert_eq!(before.len(), 2);
    let names = schema_names(&conn);
    let mut injected = MIGRATIONS[..6].to_vec();
    injected[5].sql = format!(
        "{}\nUPDATE assets SET rating=1;\nCREATE TABLE roots(x);",
        injected[5].sql
    )
    .leak();
    assert!(matches!(
        run_with(&mut conn, &injected),
        Err(DbError::MigrationFailed { version: 6, .. })
    ));
    assert_eq!(user_version(&conn).unwrap(), 5);
    assert!(conn
        .prepare("SELECT fast_rebind_state FROM locations")
        .is_err());
    assert_eq!(schema_names(&conn), names);
    assert_eq!(existing_rows(&conn), before);
    drop(conn);

    let mut conn = open_writer(&path).unwrap();
    let report = run_with(&mut conn, &MIGRATIONS[..6]).unwrap();
    assert_eq!((report.from_version, report.to_version), (5, 6));
    assert_eq!(report.applied, [6]);
    assert_eq!(user_version(&conn).unwrap(), 6);
    assert_eq!(schema_names(&conn), names);
    assert_eq!(existing_rows(&conn), before);
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM locations WHERE fast_rebind_state=0",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM note_fts WHERE note_fts MATCH '手写整理'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );

    const INSERT: &str =
        "INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key)
         VALUES(?1,'root','fresh.png','fresh.png',1,'fresh.png')";
    let orphan = conn.execute(INSERT, ["orphan"]).unwrap_err();
    assert_eq!(
        orphan.sqlite_error().unwrap().extended_code,
        SQLITE_CONSTRAINT_FOREIGNKEY
    );
    conn.execute("INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id) VALUES('fresh',1,'fresh',1,'editor')", []).unwrap();
    conn.execute(INSERT, ["fresh"]).unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT fast_rebind_state FROM locations WHERE asset_id='fresh'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    let invalid = conn
        .execute(
            "UPDATE locations SET fast_rebind_state=3 WHERE asset_id='fresh'",
            [],
        )
        .unwrap_err();
    assert_eq!(
        invalid.sqlite_error().unwrap().extended_code,
        SQLITE_CONSTRAINT_CHECK
    );
    assert!(!conn
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap());
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert!(run_with(&mut conn, &MIGRATIONS[..6]).unwrap().applied.is_empty());
}
