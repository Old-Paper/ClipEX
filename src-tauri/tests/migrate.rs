// 职责：验证迁移运行器——空库迁移、幂等重启、故障回滚、高版本拒绝与连接 PRAGMA。
// 输入：tempfile 临时目录中的一次性 SQLite 文件、内置与注入的迁移列表。
// 输出：cargo test 断言结果；不触碰用户应用数据目录。
use clipex_lib::db::connection::{open_reader, open_writer};
use clipex_lib::db::migrate::{run_migrations, run_with, user_version, Migration, MIGRATIONS};
use clipex_lib::db::{AppDb, DbError};
use rusqlite::Connection;

#[path = "support/fast_rebind_migration.rs"]
mod fast_rebind_migration;
#[path = "support/stage5d_rights_migration.rs"]
mod rights_migration;

fn schema_names(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn empty_db_migrates_to_v7_and_second_start_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    {
        let mut conn = open_writer(&path).unwrap();
        assert_eq!(user_version(&conn).unwrap(), 0);
        let report = run_migrations(&mut conn).unwrap();
        assert_eq!((report.from_version, report.to_version), (0, 7));
        assert_eq!(report.applied, vec![1, 2, 3, 4, 5, 6, 7]);
        let names = schema_names(&conn);
        for t in [
            "assets",
            "locations",
            "media_meta",
            "notes",
            "note_fts",
            "label_sets",
            "roots",
            "asset_rights",
            "asset_ai",
            "asset_ai_fts",
        ] {
            assert!(names.iter().any(|n| n == t), "missing {t}");
        }
        let ic: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ic, "ok");
    }
    // 二次启动：跳过已应用迁移且无报错
    let mut conn = open_writer(&path).unwrap();
    let before = schema_names(&conn);
    let report = run_migrations(&mut conn).unwrap();
    assert_eq!((report.from_version, report.to_version), (7, 7));
    assert!(report.applied.is_empty());
    assert_eq!(user_version(&conn).unwrap(), 7);
    assert_eq!(schema_names(&conn), before);
}

#[test]
fn v5_keeps_old_dates_unknown_and_records_only_local_imports() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = open_writer(&dir.path().join("v4.db")).unwrap();
    run_with(&mut conn, &MIGRATIONS[..4]).unwrap();
    const LOCAL: &str = "INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key) VALUES(?1,'root',?1,?1,42,?1)";
    conn.execute_batch(
        "INSERT INTO roots VALUES('root','tmp','tmp');
        INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
        VALUES('old',1,'old',37,'device'),('new',1,'new',38,'device');",
    )
    .unwrap();
    conn.execute(LOCAL, ["old"]).unwrap();
    let mut broken = MIGRATIONS[..5].to_vec();
    broken[4].sql = format!("{}\nCREATE TABLE roots(x);", broken[4].sql).leak();
    assert!(matches!(
        run_with(&mut conn, &broken),
        Err(DbError::MigrationFailed { version: 5, .. })
    ));
    assert_eq!(user_version(&conn).unwrap(), 4);
    assert!(conn.prepare("SELECT imported_at FROM assets").is_err());
    assert!(conn.prepare("SELECT file_created FROM locations").is_err());
    assert_eq!(run_with(&mut conn, &MIGRATIONS[..5]).unwrap().applied, [5]);
    assert!(!conn
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap());
    let sample = |asset: &str| {
        conn.query_row(
        "SELECT a.imported_at,l.file_created,a.updated_at FROM assets a LEFT JOIN locations l USING(asset_id) WHERE a.asset_id=?1",
        [asset], |r| Ok((r.get::<_, Option<i64>>(0)?,r.get::<_, Option<i64>>(1)?,r.get::<_, i64>(2)?)),
    ).unwrap()
    };
    assert_eq!(sample("old"), (None, None, 37));
    assert_eq!(sample("new"), (None, None, 38));
    conn.execute(LOCAL, ["new"]).unwrap();
    let first = sample("new").0.unwrap();
    assert!(first > 0);
    conn.execute(
        "UPDATE locations SET file_created=21 WHERE asset_id='new'",
        [],
    )
    .unwrap();
    assert_eq!(sample("new"), (Some(first), Some(21), 38));
    assert!(run_with(&mut conn, &MIGRATIONS[..5]).unwrap().applied.is_empty());
}

#[test]
fn failing_migration_on_empty_db_rolls_back_everything() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = open_writer(&dir.path().join("a.db")).unwrap();
    let broken = [
        MIGRATIONS[0],
        Migration {
            version: 2,
            name: "002_broken",
            sql: "CREATE TABLE extra(x INTEGER); CREATE TABLE (;",
        },
    ];
    let err = run_with(&mut conn, &broken).unwrap_err();
    assert!(
        matches!(err, DbError::MigrationFailed { version: 2, .. }),
        "{err}"
    );
    assert_eq!(user_version(&conn).unwrap(), 0);
    assert!(
        schema_names(&conn).is_empty(),
        "001 DDL must be rolled back too"
    );
}

#[test]
fn failing_migration_after_v1_keeps_version_and_schema() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = open_writer(&dir.path().join("b.db")).unwrap();
    run_with(&mut conn, &MIGRATIONS[..1]).unwrap();
    let before = schema_names(&conn);
    let broken = [
        MIGRATIONS[0],
        Migration {
            version: 2,
            name: "002_dup",
            sql: "CREATE TABLE extra(x INTEGER); CREATE TABLE roots(x);",
        },
    ];
    let err = run_with(&mut conn, &broken).unwrap_err();
    assert!(
        matches!(err, DbError::MigrationFailed { version: 2, .. }),
        "{err}"
    );
    assert_eq!(user_version(&conn).unwrap(), 1);
    assert_eq!(
        schema_names(&conn),
        before,
        "partial 002 objects must not survive"
    );
}

#[test]
fn newer_database_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = open_writer(&dir.path().join("c.db")).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    let err = run_migrations(&mut conn).unwrap_err();
    assert!(
        matches!(
            err,
            DbError::FutureVersion {
                found: 99,
                supported: 7
            }
        ),
        "{err}"
    );
}

#[test]
fn unversioned_non_empty_database_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = open_writer(&dir.path().join("d.db")).unwrap();
    conn.execute_batch("CREATE TABLE foreign_tbl(x);").unwrap();
    let err = run_migrations(&mut conn).unwrap_err();
    assert!(matches!(err, DbError::UnversionedNonEmpty), "{err}");
    assert_eq!(user_version(&conn).unwrap(), 0);
}

#[test]
fn connection_pragmas_are_applied_and_reader_is_query_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("e.db");
    let mut w = open_writer(&path).unwrap();
    run_migrations(&mut w).unwrap();
    let mode: String = w
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    let sync: i64 = w
        .pragma_query_value(None, "synchronous", |r| r.get(0))
        .unwrap();
    let bt: i64 = w
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .unwrap();
    let fk: i64 = w
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap();
    let ts: i64 = w
        .pragma_query_value(None, "temp_store", |r| r.get(0))
        .unwrap();
    let cs: i64 = w
        .pragma_query_value(None, "cache_size", |r| r.get(0))
        .unwrap();
    assert_eq!(
        (mode.as_str(), sync, bt, fk, ts, cs),
        ("wal", 1, 3000, 1, 2, -16_000)
    );
    let r = open_reader(&path).unwrap();
    let r_ts: i64 = r
        .pragma_query_value(None, "temp_store", |r| r.get(0))
        .unwrap();
    let r_cs: i64 = r
        .pragma_query_value(None, "cache_size", |r| r.get(0))
        .unwrap();
    assert_eq!((r_ts, r_cs), (2, -16_000));
    assert!(r
        .execute("INSERT INTO roots VALUES ('r','k','d')", [])
        .is_err());
}

#[test]
fn bundled_sqlite_meets_feature_floor() {
    let conn = Connection::open_in_memory().unwrap();
    let v: String = conn
        .query_row("SELECT sqlite_version()", [], |r| r.get(0))
        .unwrap();
    let parts: Vec<u32> = v.split('.').map(|p| p.parse().unwrap()).collect();
    assert!(
        parts[0] > 3 || (parts[0] == 3 && parts[1] >= 38),
        "sqlite {v} < 3.38"
    );
    conn.execute_batch("CREATE VIRTUAL TABLE t USING fts5(b, tokenize='trigram');")
        .unwrap();
    let j: String = conn
        .query_row("SELECT json_type('{}')", [], |r| r.get(0))
        .unwrap();
    assert_eq!(j, "object");
}

#[test]
fn app_db_open_reports_health() {
    let dir = tempfile::tempdir().unwrap();
    let db = AppDb::open(&dir.path().join("nested").join("library.db")).unwrap();
    let h = db.health().unwrap();
    assert_eq!(h.user_version, 7);
    assert_eq!(h.journal_mode, "wal");
    assert!(h.foreign_keys);
    assert_eq!(db.migration().applied, vec![1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn app_db_read_pool_handles_concurrent_readers() {
    let dir = tempfile::tempdir().unwrap();
    let db = std::sync::Arc::new(AppDb::open(&dir.path().join("pool.db")).unwrap());
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let db = std::sync::Arc::clone(&db);
            std::thread::spawn(move || {
                for _ in 0..8 {
                    let health = db.health().unwrap();
                    assert_eq!(health.journal_mode, "wal");
                    assert!(health.foreign_keys);
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
}
