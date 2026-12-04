// 职责：以合成素材库验证完整扫描后的静默兼容、安全合并与持久去重。
// 输入：临时挂载根、本地数据库及自造历史 SQLite 数据源。
// 输出：元数据、目录排名、扫描连续性、去重通知及原件安全断言。
#[path = "support/stage1.rs"]
mod fixture;
#[path = "support/billfish_schema.rs"]
mod schema;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

use clipex_lib::{
    cancel::CancelToken, folders::list_folders, hooks::HookSubscriber, media::scan_root,
    state::AppState,
};
use fixture::Library;
use rusqlite::{params, Connection};

const CERT_STYLE: &str =
    "  Pixabay License Certificate\r\nLicensee: Fixture\nAsset ID: 12345\r\n  ";
const HANDWRITTEN: &str = " 手写备注\r\n原字节保留  ";

#[derive(Default)]
struct Notices(AtomicUsize);

impl HookSubscriber for Notices {
    fn on_historical_metadata_imported(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn source_path(root: &Path) -> PathBuf {
    let dir = root.join(".bf");
    fs::create_dir_all(&dir).unwrap();
    dir.join("billfish.db")
}

fn create_source(path: &Path) {
    let source = Connection::open(path).unwrap();
    source.execute_batch(schema::DDL).unwrap();
    source
        .execute_batch(
            "INSERT INTO bf_folder(id,pid,name,seq) VALUES (1,0,'Zeta',1),(2,0,'Alpha',2);
         INSERT INTO bf_file(id,pid,name) VALUES (1,1,'first.txt'),(2,2,'existing.txt');
         INSERT INTO bf_tag_v2(id,name,pid) VALUES (1,'剪辑',0),(2,'转场',1);
         INSERT INTO bf_tag_join_file VALUES (1,2),(2,2);",
        )
        .unwrap();
    source
        .execute(
            "INSERT INTO bf_material_userdata(file_id,note,score) VALUES (1,?1,4),(2,?2,2)",
            params![CERT_STYLE, "不能覆盖手写备注"],
        )
        .unwrap();
}

#[test]
fn complete_scan_imports_original_notes_tags_ratings_and_order_only_once() {
    let mut lib = Library::new();
    let notices = Arc::new(Notices::default());
    lib.state.hooks.subscribe(notices.clone());
    fs::create_dir(lib.root.join("Alpha")).unwrap();
    fs::write(lib.root.join("Alpha/existing.txt"), "existing.txt").unwrap();
    lib.scan(false);
    let existing = lib.card("existing.txt").asset_id;
    let device = &lib.state.device_id;
    let db = &lib.state.db;
    db.upsert_note(&existing, HANDWRITTEN.into(), None, device)
        .unwrap();
    db.set_asset_rating(vec![existing.clone()], 5, device)
        .unwrap();
    db.set_asset_tags(&existing, vec!["本地".into()], device)
        .unwrap();

    let path = source_path(&lib.root);
    create_source(&path);
    fs::create_dir(lib.root.join("Zeta")).unwrap();
    fs::write(lib.root.join("Zeta/first.txt"), "first.txt").unwrap();
    let before = fs::read(&path).unwrap();
    let cache = path.with_file_name("internal.png");
    fs::write(&cache, "ignored payload").unwrap();
    lib.scan(false);
    assert_eq!(notices.0.load(Ordering::SeqCst), 1);
    assert_eq!(lib.page(Some(&lib.root_id), None, 0, 20).items.len(), 2);
    assert!(cache.is_file());
    assert_eq!(fs::read(&path).unwrap(), before);

    let first = lib.card("first.txt").asset_id;
    let detail = db.get_asset_detail(&first).unwrap();
    assert_eq!(detail.note_body, CERT_STYLE);
    assert_eq!(detail.tags, ["剪辑/转场"]);
    assert_eq!(detail.card.rating, 4);
    assert!(db.get_asset_rights(&first).unwrap().is_none());
    let detail = db.get_asset_detail(&existing).unwrap();
    assert_eq!(detail.note_body, HANDWRITTEN);
    assert_eq!(detail.tags, ["剪辑/转场", "本地"]);
    assert_eq!(detail.card.rating, 5);
    let folders: Vec<_> = list_folders(&lib.state, Some(lib.root_id.clone()))
        .unwrap()
        .into_iter()
        .map(|n| n.rel_dir)
        .collect();
    assert_eq!(folders, ["Zeta", "Alpha"]);

    // If detection ran again, a newly available field would be filled and the tag restored.
    db.set_asset_rating(vec![first.clone()], 0, device).unwrap();
    db.set_asset_tags(&first, vec![], device).unwrap();
    let data = lib.state.data_dir.clone();
    lib.scan(false);
    assert_eq!(notices.0.load(Ordering::SeqCst), 1);
    // Replace the process-local state, dropping its database lock before reopening.
    let replacement = AppState::open(data.with_file_name("unused"), None).unwrap();
    drop(std::mem::replace(&mut lib.state, replacement));
    let mut reopened = AppState::open(data, None).unwrap();
    reopened.hooks.subscribe(notices.clone());
    scan_root(&reopened, &lib.root_id, false, &CancelToken::new()).unwrap();
    let detail = reopened.db.get_asset_detail(&first).unwrap();
    assert_eq!(detail.card.rating, 0);
    assert!(detail.tags.is_empty());
    assert_eq!(detail.note_body, CERT_STYLE);
    assert_eq!(notices.0.load(Ordering::SeqCst), 1);
}

#[test]
fn invalid_history_does_not_fail_scan_or_prevent_a_later_success() {
    let mut lib = Library::new();
    let notices = Arc::new(Notices::default());
    lib.state.hooks.subscribe(notices.clone());
    let path = source_path(&lib.root);
    let asset = lib.root.join("Zeta/first.txt");
    fs::create_dir(asset.parent().unwrap()).unwrap();
    fs::write(asset, "fixture asset").unwrap();
    fs::write(&path, b"fixture invalid database").unwrap();
    lib.scan(false);
    let id = lib.card("first.txt").asset_id;
    assert!(lib
        .state
        .db
        .get_asset_detail(&id)
        .unwrap()
        .note_body
        .is_empty());
    assert_eq!(notices.0.load(Ordering::SeqCst), 0);
    fs::rename(&path, path.with_file_name("fixture-invalid.db")).unwrap();
    create_source(&path);
    lib.scan(false);
    assert_eq!(
        lib.state.db.get_asset_detail(&id).unwrap().note_body,
        CERT_STYLE
    );
    assert_eq!(notices.0.load(Ordering::SeqCst), 1);
}
