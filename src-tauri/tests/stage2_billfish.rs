// 职责：用合成 Billfish 数据库验证只读迁移、安全匹配与事务幂等。
// 输入：真实表结构的临时 DB/WAL/SHM、测试挂载根及本机数据库。
// 输出：精确统计、搜索、时钟、目录顺序、源指纹和临时清理断言。
#[path = "support/stage1.rs"]
mod fixture;
#[path = "support/billfish_legacy.rs"]
mod legacy;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use clipex_lib::{
    billfish::{apply, preview, BillfishImportRequest, BillfishImportResult, BillfishNotePolicy},
    folders::list_folders,
    models::AssetCardQuery,
};
use fixture::Library;
use rusqlite::Connection;

const FILES: [&str; 3] = ["billfish.db", "billfish.db-wal", "billfish.db-shm"];
#[path = "support/billfish_schema.rs"]
mod schema;
use schema::DDL;

fn source(lib: &Library) -> PathBuf {
    let dir = lib.root.join(".bf");
    fs::create_dir(&dir).unwrap();
    dir
}

fn family(dir: &Path) -> [(Vec<u8>, SystemTime); 3] {
    FILES.map(|name| {
        let path = dir.join(name);
        (
            fs::read(&path).unwrap(),
            fs::metadata(path).unwrap().modified().unwrap(),
        )
    })
}

fn snapshots() -> BTreeSet<PathBuf> {
    fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("clipex_bf_")
        })
        .collect()
}

fn write(lib: &Library, rel: &str) {
    let path = lib.root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, rel).unwrap();
}

fn request(lib: &Library) -> BillfishImportRequest {
    BillfishImportRequest {
        root_id: lib.root_id.clone(),
        import_notes: true,
        import_ratings: true,
        import_tags: true,
        import_folder_order: true,
        note_policy: BillfishNotePolicy::SkipExisting,
    }
}

#[test]
fn billfish_synthetic_end_to_end_and_failure_cleanup() {
    let initial = snapshots();
    normal();
    malformed();
    legacy::legacy_tag_table_respects_apply_switches();
    assert_eq!(
        snapshots(),
        initial,
        "all snapshot directories must be cleaned"
    );
}

fn normal() {
    let lib = Library::new();
    for path in [
        "Zeta/Nest/A.txt",
        "Alpha/B.txt",
        "Zeta/hidden.txt",
        "Recycled/dead.txt",
        "Zeta/material-trash.txt",
        "Zeta/ambiguous.txt",
        "Zeta/vanished.txt",
        "Zeta/weird-score.txt",
    ] {
        write(&lib, path);
    }
    fs::create_dir(lib.root.join("Zeta/First")).unwrap();
    fs::create_dir(lib.root.join("LaterUnrelated")).unwrap();
    lib.scan(false);
    fs::remove_file(lib.root.join("Zeta/vanished.txt")).unwrap();
    lib.scan(false);
    let a = lib.card("A.txt").asset_id;
    let b = lib.card("B.txt").asset_id;
    let db = &lib.state.db;
    let device = &lib.state.device_id;
    db.upsert_note(&b, "  手写\r\n保留  ".into(), None, device)
        .unwrap();
    db.set_asset_rating(vec![b.clone()], 5, device).unwrap();
    db.set_asset_tags(&b, vec!["本地".into(), "类别/一级".into()], device)
        .unwrap();

    let dir = source(&lib);
    let src = Connection::open(dir.join(FILES[0])).unwrap();
    src.execute_batch(DDL).unwrap();
    src.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; BEGIN;
      INSERT INTO bf_folder(id,pid,name,seq,hide,is_recycle) VALUES
        (1,0,'zeta',-2e-06,0,0), (2,0,'Alpha',-2e-06,0,0), (3,1,'nest',9,0,0),
        (4,0,'Recycled',-100,0,1), (5,4,'nested',0,0,0), (6,0,'NoDisk',-200,0,0),
        (7,1,'First',10,0,0), (8,0,'LocalInvalid',9e999,0,0);
      INSERT INTO bf_file(id,pid,name,is_hide) VALUES
        (1,3,'a.TXT',0), (2,2,'B.txt',0), (3,1,'hidden.txt',1), (4,4,'dead.txt',0),
        (5,1,'ambiguous.txt',0), (6,1,'AMBIGUOUS.TXT',0), (7,1,'material-trash.txt',0),
        (8,1,'vanished.txt',0), (9,-1,'orphan.txt',0), (10,1,'weird-score.txt',0),
        (11,5,'under-recycled.txt',0), (12,1,'..\\escape.txt',0);
      INSERT INTO bf_material_v2(file_id,is_recycle) VALUES (7,1);
      INSERT INTO bf_material_userdata(file_id,note,score) VALUES
        (1,'  火焰特效'||char(13)||char(10)||'第二行'||char(13)||'第三行  ',4),
        (2,'附录内容',2), (3,'不应导入',3), (4,'已回收',3), (5,'重名',5),
        (7,'被回收',5), (8,'路径下线',5), (10,'',2.5);
      INSERT INTO bf_tag_v2 VALUES(1,'类别',0,0,0),(2,' 一级 ',1,0,0),(3,'最高',99,0,0),(4,'环一',5,0,0),(5,'环二',4,0,0);
      INSERT INTO bf_tag_join_file VALUES(1,2),(1,2),(1,3),(1,4),(2,2),(4,3),(5,3);
      COMMIT;",
    )
    .unwrap();
    // Reconstruct a closed-but-uncheckpointed source with real WAL and SHM bytes.
    let snapshot = family(&dir);
    drop(src);
    for (name, (bytes, _)) in FILES.iter().zip(&snapshot) {
        fs::write(dir.join(name), bytes).unwrap();
    }
    let before = family(&dir);
    let order_path = lib.state.data_dir.join("folder_order.json");
    let p = preview(&lib.state, &lib.root_id).unwrap();
    assert_eq!((p.matched, p.unmatched), (3, 3));
    assert_eq!(
        (p.notes_add, p.notes_skip, p.ratings_add, p.ratings_skip),
        (1, 1, 1, 1)
    );
    assert_eq!(
        (
            p.tags_create,
            p.tag_bindings,
            p.folder_groups,
            p.reordered_folders
        ),
        (1, 2, 2, 4)
    );
    assert!(!order_path.exists());
    assert_eq!(db.get_asset_detail(&a).unwrap().note_body, "");
    assert_eq!(family(&dir), before);

    db.writer()
        .execute(|conn| {
            conn.execute_batch(
                "CREATE TRIGGER synthetic_rating_failure BEFORE UPDATE OF rating ON assets
         BEGIN SELECT RAISE(ABORT, 'fixture rejection'); END;",
            )
        })
        .unwrap();
    assert!(apply(&lib.state, request(&lib)).is_err());
    assert_eq!(db.get_asset_detail(&a).unwrap().note_body, "");
    assert!(!order_path.exists());
    db.writer()
        .execute(|conn| conn.execute_batch("DROP TRIGGER synthetic_rating_failure;"))
        .unwrap();

    assert_eq!(
        apply(&lib.state, request(&lib)).unwrap(),
        BillfishImportResult {
            notes_updated: 1,
            ratings_updated: 1,
            tags_created: 1,
            tag_bindings_added: 2,
            folder_groups_updated: 2,
            folders_reordered: 4,
        }
    );
    let detail = db.get_asset_detail(&a).unwrap();
    assert_eq!(detail.note_body, "  火焰特效\r\n第二行\r第三行  ");
    assert_eq!(detail.card.rating, 4);
    assert_eq!(detail.tags, ["最高", "类别/一级"]);
    let untouched = db.get_asset_detail(&b).unwrap();
    assert_eq!(untouched.note_body, "  手写\r\n保留  ");
    assert_eq!(untouched.card.rating, 5);
    assert_eq!(untouched.tags, ["本地", "类别/一级"]);
    assert_eq!(
        db.list_asset_cards(AssetCardQuery {
            search_text: Some("火焰特效".into()),
            limit: 20,
            ..Default::default()
        })
        .unwrap()
        .items[0]
            .asset_id,
        a
    );
    let folder_paths = list_folders(&lib.state, Some(lib.root_id.clone()))
        .unwrap()
        .into_iter()
        .map(|n| n.rel_dir)
        .collect::<Vec<_>>();
    assert_eq!(
        folder_paths,
        [
            "Zeta",
            "Zeta/Nest",
            "Zeta/First",
            "Alpha",
            "LaterUnrelated",
            "Recycled"
        ]
    );
    let order_after = (
        fs::read(&order_path).unwrap(),
        fs::metadata(&order_path).unwrap().modified().unwrap(),
    );
    let clocks = |asset: String| {
        db.writer().execute(move |conn| conn.query_row(
        "SELECT a.updated_at,a.device_id,n.updated_at,n.device_id,s.updated_at,s.device_id
         FROM assets a JOIN notes n USING(asset_id) JOIN label_sets s USING(asset_id) WHERE asset_id=?1",
        [&asset], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, String>(5)?)),
    )).unwrap()
    };
    let first = clocks(a.clone());
    assert_eq!((&first.1, &first.3, &first.5), (device, device, device));
    assert_eq!(
        apply(&lib.state, request(&lib)).unwrap(),
        BillfishImportResult::default()
    );
    assert_eq!(clocks(a.clone()), first);
    assert_eq!(
        (
            fs::read(&order_path).unwrap(),
            fs::metadata(&order_path).unwrap().modified().unwrap()
        ),
        order_after
    );
    let mut append = request(&lib);
    append.note_policy = BillfishNotePolicy::AppendExisting;
    assert_eq!(apply(&lib.state, append.clone()).unwrap().notes_updated, 1);
    assert_eq!(
        db.get_asset_detail(&b).unwrap().note_body,
        "  手写\r\n保留  \n\n附录内容"
    );
    let appended = clocks(b.clone());
    assert_eq!(
        apply(&lib.state, append).unwrap(),
        BillfishImportResult::default()
    );
    assert_eq!(clocks(b), appended);
    assert_eq!(family(&dir), before);
    db.writer()
        .execute(|conn| {
            conn.execute_batch("INSERT INTO note_fts(note_fts,rank) VALUES('integrity-check',1);")
        })
        .unwrap();
}

fn malformed() {
    let lib = Library::new();
    assert_eq!(
        preview(&lib.state, &lib.root_id).unwrap_err().code,
        "billfish_not_found"
    );
    let dir = source(&lib);
    let path = dir.join(FILES[0]);
    fs::write(&path, b"synthetic bad database").unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let err = apply(&lib.state, request(&lib)).unwrap_err();
    assert_eq!(err.code, "billfish_invalid_db");
    assert!(!err.message.contains(".bf"));
    assert_eq!(fs::read(&path).unwrap(), b"synthetic bad database");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
}
