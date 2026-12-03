// 职责：验证快扫只投递根 UUID，历史数据只写到身份已确定的素材。
// 输入：临时挂载目录、共享的合成 Billfish 表结构与一次指纹补齐。
// 输出：取消、延后、持久去重、原件不变及只读历史源回归断言。
#[path = "../../tests/support/billfish_schema.rs"]
mod schema;
use super::{step, Attempt};
use crate::{
    billfish::scan_and_notify, cancel::CancelToken, hooks::HookSubscriber, state::AppState,
};
use std::{
    fs,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

#[derive(Default)]
struct Events {
    scans: AtomicUsize,
    notices: AtomicUsize,
}
impl HookSubscriber for Events {
    fn on_root_index_complete(&self, _: &str) {
        self.scans.fetch_add(1, Ordering::SeqCst);
    }
    fn on_historical_metadata_imported(&self) {
        self.notices.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn full_fast_scan_defers_notes_until_identity_settles() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("media");
    let source = root.join(".bf").join("billfish.db");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(root.join("clip.txt"), b"clip").unwrap();
    let conn = rusqlite::Connection::open(&source).unwrap();
    conn.execute_batch(schema::DDL).unwrap();
    conn.execute_batch(
        "INSERT INTO bf_file(id,pid,name) VALUES(1,0,'clip.txt');
        INSERT INTO bf_material_userdata(file_id,note,score) VALUES(1,'history',4);",
    )
    .unwrap();
    drop(conn);
    let before = fs::read(&source).unwrap();
    let mut state = AppState::open(base.join("private"), None).unwrap();
    let root_id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
    let events = Arc::new(Events::default());
    state.hooks.subscribe(events.clone());
    let off = CancelToken::new();
    off.cancel();
    assert!(scan_and_notify(&state, &root_id, false, &off).is_err());
    assert_eq!(events.scans.load(Ordering::SeqCst), 0);
    let summary = scan_and_notify(&state, &root_id, false, &CancelToken::new()).unwrap();
    assert!(summary.complete);
    assert_eq!(events.scans.load(Ordering::SeqCst), 1);
    let id = match step(&state, &root_id, None).unwrap() {
        Attempt::Identity(id) => id,
        _ => panic!("expected provisional identity"),
    };
    assert!(state.db.get_asset_detail(&id).unwrap().note_body.is_empty());
    assert!(matches!(
        step(&state, &root_id, Some(id.clone())).unwrap(),
        Attempt::Identity(_)
    ));
    assert_eq!(events.notices.load(Ordering::SeqCst), 0);
    let target = id.clone();
    let digest = crate::media::fast_fingerprint(&root.join("clip.txt")).unwrap();
    state
        .db
        .writer()
        .execute(move |conn| {
            conn.execute(
                "UPDATE assets SET fingerprint=?1 WHERE asset_id=?2",
                rusqlite::params![digest, target],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        step(&state, &root_id, Some(id.clone())).unwrap(),
        Attempt::Done
    ));
    assert!(matches!(
        step(&state, &root_id, None).unwrap(),
        Attempt::Done
    ));
    let detail = state.db.get_asset_detail(&id).unwrap();
    assert_eq!(detail.note_body, "history");
    assert_eq!(detail.card.rating, 4);
    assert_eq!(events.notices.load(Ordering::SeqCst), 1);
    assert_eq!(fs::read(&source).unwrap(), before);
}
