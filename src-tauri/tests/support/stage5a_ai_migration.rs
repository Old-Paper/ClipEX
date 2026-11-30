// 职责：验证 AI v3 升级、事务回滚和独立全文索引。
// 输入：一次性 v2 SQLite 文件、合成素材、手写备注与两字中文词。
// 输出：幂等、外键、备注隔离及 FTS 插入／更新／清除断言。
use clipex_lib::db::{
    connection::open_writer,
    migrate::{run_with, user_version, Migration, MIGRATIONS},
    DbError,
};
use rusqlite::{ffi::SQLITE_CONSTRAINT_FOREIGNKEY, params, Connection};

const INSERT: &str = "INSERT INTO asset_ai(asset_id,status,asset_category,summary,moods_json,\
    keywords_json,media_traits,provider_kind,model_id,source_fingerprint,analyzed_at,updated_at) \
    VALUES(?1,'ready','平面图片','合成测试','[\"空灵\",\"静谧\"]','[\"灯塔\",\"海岸\"]',\
    '柔光','openai','synthetic','fixture',1,1)";

fn names(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_schema ORDER BY name")
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn assert_legacy(conn: &Connection) {
    let (body, t, author, clock): (String, i64, String, i64) = conn
        .query_row(
            "SELECT notes.body,notes.updated_at,asset_rights.author_name,asset_rights.updated_at \
             FROM notes JOIN asset_rights USING(asset_id) WHERE notes.asset_id='synthetic'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (body.as_str(), t, author.as_str(), clock),
        ("手写备注不覆盖", 7, "旧作者", 8)
    );
    let indexed: i64 = conn
        .query_row(
            "SELECT count(*) FROM note_fts WHERE note_fts MATCH '手写备注'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(indexed, 1);
}

fn assert_match(conn: &Connection, column: &str, term: &str, expected: bool) {
    let mut stmt = conn
        .prepare("SELECT asset_id FROM asset_ai_fts WHERE asset_ai_fts MATCH ?1 ORDER BY asset_id")
        .unwrap();
    let ids: Vec<String> = stmt
        .query_map([format!("{column}:\"{term}\"")], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    if expected {
        assert_eq!(ids, ["synthetic"], "{column}: {term}");
    } else {
        assert!(ids.is_empty(), "{column}: {term}");
    }
}

#[test]
fn populated_v2_rolls_back_real_v3_ddl_then_upgrades_and_replays() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("library.db");
    let mut conn = open_writer(&path).unwrap();
    let prior = &MIGRATIONS[..2];
    run_with(&mut conn, prior).unwrap();
    conn.execute_batch(
        "INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id) \
         VALUES('synthetic',1,'fixture',1,'device');\n         INSERT INTO notes(asset_id,body,updated_at,device_id) \
         VALUES('synthetic','手写备注不覆盖',7,'device');\n         INSERT INTO asset_rights(asset_id,author_name,updated_at,device_id) \
         VALUES('synthetic','旧作者',8,'device');",
    )
    .unwrap();
    assert_eq!(user_version(&conn).unwrap(), 2);
    let before = names(&conn);
    let fail = format!(
        "{}\n{};\nCREATE TABLE roots(duplicate INTEGER);",
        MIGRATIONS[2].sql,
        INSERT.replace("?1", "'synthetic'"),
    );
    // Migration contracts require static SQL; this one injected statement exists only in the test.
    let injected = [
        prior[0],
        prior[1],
        Migration {
            version: 3,
            name: "003_fault",
            sql: String::leak(fail),
        },
    ];
    let error = run_with(&mut conn, &injected).unwrap_err();
    assert!(
        matches!(error, DbError::MigrationFailed { version: 3, .. }),
        "{error}"
    );
    assert_eq!(user_version(&conn).unwrap(), 2);
    assert_eq!(
        names(&conn),
        before,
        "v3 table, FTS shadow objects and triggers must roll back"
    );
    assert_legacy(&conn);
    drop(conn);

    let mut conn = open_writer(&path).unwrap();
    let report = run_with(&mut conn, &MIGRATIONS[..3]).unwrap();
    assert_eq!((report.from_version, report.to_version), (2, 3));
    assert_eq!(report.applied, [3]);
    let orphan = conn.execute(INSERT, ["missing"]).unwrap_err();
    assert!(
        matches!(orphan, rusqlite::Error::SqliteFailure(f, _) if f.extended_code == SQLITE_CONSTRAINT_FOREIGNKEY)
    );
    conn.execute(INSERT, ["synthetic"]).unwrap();
    assert_match(&conn, "moods_text", "空灵", true);
    assert_match(&conn, "moods_text", "静谧", true);
    assert_match(&conn, "keywords_text", "灯塔", true);
    assert_match(&conn, "keywords_text", "海岸", true);

    let upgraded = names(&conn);
    conn.execute_batch(MIGRATIONS[2].sql).unwrap();
    assert_eq!(names(&conn), upgraded);
    assert_match(&conn, "moods_text", "空灵", true); // no replacement or duplicate postings
    assert!(run_with(&mut conn, &MIGRATIONS[..3])
        .unwrap()
        .applied
        .is_empty());
    assert_eq!(user_version(&conn).unwrap(), 3);

    conn.execute(
        "UPDATE asset_ai SET moods_json=?1,keywords_json=?2,updated_at=2 WHERE asset_id='synthetic'",
        params![r#"["阴郁"]"#, r#"["沙丘"]"#],
    )
    .unwrap();
    for (column, old, new) in [
        ("moods_text", "空灵", "阴郁"),
        ("keywords_text", "灯塔", "沙丘"),
    ] {
        assert_match(&conn, column, old, false);
        assert_match(&conn, column, new, true);
    }
    conn.execute(
        "UPDATE asset_ai SET status='failed',error_code='ai_fixture'",
        [],
    )
    .unwrap();
    assert_match(&conn, "moods_text", "阴郁", false);
    conn.execute("UPDATE asset_ai SET status='ready',error_code=NULL", [])
        .unwrap();
    assert_match(&conn, "moods_text", "阴郁", true);
    conn.execute("DELETE FROM asset_ai WHERE asset_id='synthetic'", [])
        .unwrap();
    assert_match(&conn, "moods_text", "阴郁", false);
    assert_match(&conn, "keywords_text", "沙丘", false);
    assert_legacy(&conn);

    conn.execute(INSERT, ["synthetic"]).unwrap();
    conn.execute("DELETE FROM assets WHERE asset_id='synthetic'", [])
        .unwrap();
    assert_match(&conn, "moods_text", "空灵", false);
    assert_eq!(
        conn.query_row("SELECT count(*) FROM asset_ai", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    conn.execute(
        "INSERT INTO asset_ai_fts(asset_ai_fts) VALUES('integrity-check')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO note_fts(note_fts,rank) VALUES('integrity-check',1)",
        [],
    )
    .unwrap();
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert!(!conn
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap());
}
