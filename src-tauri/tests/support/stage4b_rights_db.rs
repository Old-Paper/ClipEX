// 职责：验证独立版权表、维护操作、证书和保存的外链。
// 输入：临时 SQLite 库中的合成素材与版权字段。
// 输出：迁移、精确字节边界、级联与验证回归断言。
use super::{request, ALPHA, CERT, ID, URL};
use clipex_lib::{
    db::{
        connection::open_writer,
        migrate::{run_migrations, run_with, MIGRATIONS},
        AppDb,
    },
    external::asset_source_url_target,
};
use uuid::Uuid;

fn insert_asset(db: &AppDb) -> String {
    let id = Uuid::new_v4().to_string();
    let asset_id = id.clone();
    db.writer()
        .execute(move |c| {
            c.execute(
                "INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id) \
         VALUES(?1,1,'synthetic-fingerprint',1,?2)",
                [&asset_id, ALPHA],
            )
        })
        .unwrap();
    id
}

#[test]
fn migrations_crud_and_certificate_limits() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("library.db");
    let mut conn = open_writer(&path).unwrap();
    run_with(&mut conn, &MIGRATIONS[..1]).unwrap();
    assert_eq!(run_migrations(&mut conn).unwrap().applied, vec![2, 3, 4, 5, 6, 7]);
    conn.execute_batch(MIGRATIONS[1].sql).unwrap();
    assert!(run_migrations(&mut conn).unwrap().applied.is_empty());
    drop(conn);

    let db = AppDb::open(&path).unwrap();
    let id = insert_asset(&db);
    assert!(db.get_asset_rights(&id).unwrap().is_none());
    let first = db.save_asset_rights(request(&id), ALPHA).unwrap();
    assert_eq!(first.certificate_text.as_bytes(), CERT.as_bytes());
    assert_eq!(asset_source_url_target(&db, &id).unwrap().as_str(), URL);
    assert_eq!(
        db.find_asset_rights_by_platform_id("Pixabay", ID)
            .unwrap()
            .len(),
        1
    );
    let mut edit = request(&id);
    edit.author_name = "改名".into();
    edit.certificate_text = None;
    let second = db.save_asset_rights(edit, ALPHA).unwrap();
    assert!(second.updated_at > first.updated_at);
    assert_eq!(second.certificate_saved_at, first.certificate_saved_at);
    assert_eq!(second.certificate_text.as_bytes(), CERT.as_bytes());

    let limit = "é".repeat(128 * 1024);
    let full = db
        .bind_asset_rights_certificate("Pixabay", ID, limit.clone(), ALPHA)
        .unwrap();
    assert_eq!(full.certificate_text, limit);
    assert_eq!(full.certificate_saved_at, Some(full.updated_at));
    let mut invalid = request(&id);
    invalid.certificate_text = Some(format!("{limit}x"));
    assert!(db.save_asset_rights(invalid, ALPHA).is_err());
    let cleared = db
        .bind_asset_rights_certificate("Pixabay", ID, String::new(), ALPHA)
        .unwrap();
    assert!(cleared.certificate_text.is_empty());
    assert_eq!(cleared.certificate_saved_at, None);

    let other = insert_asset(&db);
    db.save_asset_rights(request(&other), ALPHA).unwrap();
    assert!(db
        .bind_asset_rights_certificate("Pixabay", ID, "ambiguous".into(), ALPHA)
        .is_err());
    let deleted = id.clone();
    db.writer()
        .execute(move |c| {
            c.execute("DELETE FROM assets WHERE asset_id=?1", [&deleted])?;
            c.query_row(
                "SELECT count(*) FROM asset_rights WHERE asset_id=?1",
                [&deleted],
                |r| {
                    assert_eq!(r.get::<_, i64>(0)?, 0);
                    Ok(())
                },
            )
        })
        .unwrap();
    assert!(db.get_asset_rights(&id).is_err());
}

#[test]
fn unsafe_source_urls_do_not_replace_saved_target() {
    let temp = tempfile::tempdir().unwrap();
    let db = AppDb::open(&temp.path().join("library.db")).unwrap();
    let id = insert_asset(&db);
    let saved = db.save_asset_rights(request(&id), ALPHA).unwrap();
    for url in [
        "javascript:alert(1)",
        "file:///C:/Windows/",
        "ftp://example.com/a",
        "//example.com/a",
        "https:///example.com/",
        "https://",
        "https://example.com/a b",
        "https://example.com/a\nb",
        "https://example.com/a\\b",
        "https://example.com/a/../b",
        "https://example.com/%2e%2e/b",
    ] {
        let mut edit = request(&id);
        edit.source_url = url.into();
        assert!(
            db.save_asset_rights(edit, ALPHA).is_err(),
            "accepted {url:?}"
        );
        assert_eq!(
            db.get_asset_rights(&id).unwrap().unwrap().updated_at,
            saved.updated_at
        );
    }
    // Opening must still reject bad legacy/corrupted values stored without the write API.
    let poisoned = id.clone();
    db.writer()
        .execute(move |c| {
            c.execute(
                "UPDATE asset_rights SET source_url='file:///Q:/fixture/' WHERE asset_id=?1",
                [&poisoned],
            )
        })
        .unwrap();
    assert!(asset_source_url_target(&db, &id).is_err());
}
