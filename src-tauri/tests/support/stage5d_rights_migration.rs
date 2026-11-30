// 职责：验证 v3 版权表升级只扩展许可状态并保持回滚能力。
// 输入：含全部历史状态、索引和原始证书字节的临时 v3 库。
// 输出：数据、索引、外键、重放和注入失败的可复查断言。
use super::*;
use rusqlite::{params, ErrorCode};

fn rights_rows(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare(
            "SELECT json_array(asset_id,license_status,source_platform,author_name,source_url,
            source_asset_id,license_label,downloaded_at,hex(certificate_text),certificate_saved_at,
            updated_at,device_id) FROM asset_rights ORDER BY asset_id",
        )
        .unwrap();
    stmt.query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn v4_preserves_legacy_rows_and_constraints_even_on_replay_or_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = open_writer(&dir.path().join("v3.db")).unwrap();
    run_with(&mut conn, &MIGRATIONS[..3]).unwrap();
    for status in [
        "unverified",
        "royalty_free",
        "attribution_required",
        "reference_only",
    ] {
        conn.execute(
            "INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id) VALUES(?1,9,?1,21,'d')",
            [status],
        ).unwrap();
        conn.execute(
            "INSERT INTO asset_rights VALUES(?1,?1,'Pixabay','作者','https://example.test/item',
                '42','历史许可',2,?2,3,21,'历史设备')",
            params![status, "授权\r\n\0原文\t"],
        )
        .unwrap();
    }
    let before = rights_rows(&conn);
    let names = schema_names(&conn);
    let index_sql = |db: &Connection| -> String {
        db.query_row(
            "SELECT sql FROM sqlite_schema WHERE name='asset_rights_source_lookup'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    let index_before = index_sql(&conn);
    let mut injected = MIGRATIONS.to_vec();
    injected[3].sql = format!("{}\nCREATE TABLE roots(x);", injected[3].sql).leak();
    assert!(matches!(
        run_with(&mut conn, &injected),
        Err(DbError::MigrationFailed { version: 4, .. })
    ));
    assert_eq!(user_version(&conn).unwrap(), 3);
    assert_eq!(rights_rows(&conn), before);
    assert_eq!(schema_names(&conn), names);
    assert_eq!(index_sql(&conn), index_before);
    let report = run_with(&mut conn, &MIGRATIONS[..4]).unwrap();
    assert_eq!((report.from_version, report.to_version), (3, 4));
    assert_eq!(report.applied, [4]);
    assert_eq!(rights_rows(&conn), before);
    assert_eq!(schema_names(&conn), names);
    assert_eq!(index_sql(&conn), index_before);
    for token in ["paid_commercial", "non_commercial", "unknown"] {
        conn.execute(
            "UPDATE asset_rights SET license_status=?1 WHERE asset_id='unverified'",
            [token],
        )
        .unwrap();
    }
    let expanded = rights_rows(&conn);
    let replay = conn.transaction().unwrap();
    replay.execute_batch(MIGRATIONS[3].sql).unwrap();
    replay.commit().unwrap();
    assert_eq!(rights_rows(&conn), expanded);
    assert_eq!(index_sql(&conn), index_before);
    assert!(run_with(&mut conn, &MIGRATIONS[..4])
        .unwrap()
        .applied
        .is_empty());
    let orphan = conn
        .execute(
            "INSERT INTO asset_rights(asset_id,updated_at,device_id) VALUES('missing',1,'d')",
            [],
        )
        .unwrap_err();
    assert_eq!(
        orphan.sqlite_error_code(),
        Some(ErrorCode::ConstraintViolation)
    );
    conn.execute("DELETE FROM assets WHERE asset_id='reference_only'", [])
        .unwrap();
    assert_eq!(rights_rows(&conn).len(), 3);
    assert!(!conn
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap());
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
}
