// 职责：验证工作区跨素材根的查询隔离、全库回退与安全取消挂载。
// 输入：临时 LibA 与 LibB、真实索引扫描及本地排序配置。
// 输出：根树、分页卡片、FTS、标签计数、撤销和磁盘保留断言。
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
};

use clipex_lib::{
    cancel::CancelToken,
    folders::{list_folders, mount_root, remove_root, reorder_folder},
    media::scan_root,
    models::{AssetCardQuery, FolderNode, IpcError},
    state::AppState,
};

struct Workspace {
    state: AppState,
    a_dir: PathBuf,
    b_dir: PathBuf,
    a: String,
    b: String,
    _temp: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let state = AppState::open(base.join("app"), None).unwrap();
        let a_dir = base.join("LibA");
        let b_dir = base.join("LibB");
        for root in [&a_dir, &b_dir] {
            fs::create_dir_all(root.join("Empty")).unwrap();
            fs::create_dir_all(root.join("Shared/Nested")).unwrap();
        }
        let a = mount_root(&state, &a_dir).unwrap().root_id;
        let b = mount_root(&state, &b_dir).unwrap().root_id;
        Self {
            state,
            a_dir,
            b_dir,
            a,
            b,
            _temp: temp,
        }
    }

    fn scan(&self, root: &str) -> u32 {
        let result = scan_root(&self.state, root, false, &CancelToken::new()).unwrap();
        assert!(result.complete, "{result:?}");
        assert_eq!(result.deferred, 0);
        result.marked_missing
    }

    fn cards(
        &self,
        root: Option<&str>,
        folder: Option<&str>,
        search: Option<&str>,
        tag: Option<&str>,
    ) -> Vec<(String, String)> {
        let page = self
            .state
            .db
            .list_asset_cards(AssetCardQuery {
                root_id: root.map(str::to_owned),
                folder_rel_path: folder.map(str::to_owned),
                search_text: search.map(str::to_owned),
                tag_prefix: tag.map(str::to_owned),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total as usize, page.items.len());
        let mut items = page
            .items
            .into_iter()
            .map(|card| (card.file_name.unwrap(), card.asset_id))
            .collect::<Vec<_>>();
        items.sort();
        items
    }

    fn tree(&self, root: Option<&str>) -> Vec<FolderNode> {
        list_folders(&self.state, root.map(str::to_owned)).unwrap()
    }

    fn tags(&self, root: Option<&str>) -> Vec<(String, u32)> {
        self.state
            .db
            .list_tags_scoped(root)
            .unwrap()
            .into_iter()
            .map(|entry| (entry.tag, entry.asset_count))
            .collect()
    }
}

fn write(dir: &Path, rel: &str, bytes: &[u8]) {
    fs::write(dir.join(rel), bytes).unwrap();
}

#[test]
fn scoped_trees_cards_fts_and_counts_do_not_cross_mounts() {
    let ws = Workspace::new();
    write(&ws.a_dir, "Shared/alpha.txt", b"alpha bytes");
    write(&ws.a_dir, "Shared/offline.txt", b"offline bytes");
    write(&ws.b_dir, "Shared/Nested/beta.txt", b"beta bytes");
    ws.scan(&ws.a);
    ws.scan(&ws.b);
    let alpha = ws.cards(Some(&ws.a), None, None, None)[0].clone();
    let offline = ws.cards(Some(&ws.a), None, None, None)[1].clone();
    let beta = ws.cards(Some(&ws.b), None, None, None)[0].clone();
    assert_eq!(
        (&*alpha.0, &*offline.0, &*beta.0),
        ("alpha.txt", "offline.txt", "beta.txt")
    );
    let db = &ws.state.db;
    let device = &ws.state.device_id;
    db.upsert_note(&alpha.1, "shared-needle in Alpha".into(), None, device)
        .unwrap();
    db.upsert_note(&beta.1, "shared-needle in Beta".into(), None, device)
        .unwrap();
    for ((_, id), tags) in [
        (&alpha, vec!["a/only", "shared"]),
        (&offline, vec!["offline"]),
        (&beta, vec!["b/only", "shared"]),
    ] {
        db.set_asset_tags(id, tags.into_iter().map(str::to_owned).collect(), device)
            .unwrap();
    }
    fs::remove_file(ws.a_dir.join("Shared/offline.txt")).unwrap();
    assert_eq!(ws.scan(&ws.a), 1);

    let a = ws.tree(Some(&ws.a));
    let b = ws.tree(Some(&ws.b));
    assert!(a.iter().all(|row| row.root_id == ws.a));
    assert!(b.iter().all(|row| row.root_id == ws.b));
    let counts = |rows: Vec<FolderNode>| {
        rows.into_iter()
            .map(|n| (n.rel_dir, n.direct_count, n.total_count))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        counts(a),
        [
            ("Empty".into(), 0, 0),
            ("Shared".into(), 1, 1),
            ("Shared/Nested".into(), 0, 0)
        ]
    );
    assert_eq!(
        counts(b),
        [
            ("Empty".into(), 0, 0),
            ("Shared".into(), 0, 1),
            ("Shared/Nested".into(), 1, 1)
        ]
    );
    assert_eq!(ws.tree(None).len(), 6);
    for (root, item) in [(&ws.a, &alpha), (&ws.b, &beta)] {
        assert_eq!(
            ws.cards(
                Some(root),
                Some("Shared"),
                Some("shared-needle"),
                Some("shared")
            ),
            [item.clone()]
        );
    }
    assert_eq!(
        ws.cards(None, None, Some("shared-needle"), None),
        [alpha, beta]
    );
    assert!(ws.cards(Some(&ws.a), None, Some("Beta"), None).is_empty());

    let summary = |a, b, shared| {
        vec![
            ("a/only".into(), a),
            ("b/only".into(), b),
            ("offline".into(), 0),
            ("shared".into(), shared),
        ]
    };
    assert_eq!(ws.tags(None), summary(1, 1, 2));
    assert_eq!(ws.tags(Some(&ws.a)), summary(1, 0, 1));
    assert_eq!(ws.tags(Some(&ws.b)), summary(0, 1, 1));
    assert_eq!(db.list_tags().unwrap(), db.list_tags_scoped(None).unwrap());
    assert!(db.list_tags_scoped(Some("not-a-root-id")).is_err());
}

#[test]
fn detach_preserves_originals_metadata_and_other_root_order() {
    let ws = Workspace::new();
    write(&ws.a_dir, "Shared/alpha.txt", b"alpha original");
    write(&ws.b_dir, "Shared/beta.txt", b"beta original");
    ws.scan(&ws.a);
    ws.scan(&ws.b);
    let (s, a, b) = (&ws.state, &ws.a, &ws.b);
    let alpha = ws.cards(Some(a), None, None, None)[0].1.clone();
    let beta = ws.cards(Some(b), None, None, None)[0].clone();
    s.db.upsert_note(&alpha, "unique detached note".into(), None, &s.device_id)
        .unwrap();
    s.db.set_asset_rating(vec![alpha.clone()], 4, &s.device_id)
        .unwrap();
    s.db.set_asset_tags(&alpha, vec!["retained".into()], &s.device_id)
        .unwrap();
    reorder_folder(s, b, "Shared", "Empty", false).unwrap();
    let b_order = ws.tree(Some(b));
    assert_eq!(b_order[0].rel_dir, "Shared");
    assert_eq!(ws.tree(Some(a))[0].rel_dir, "Empty");

    s.settings
        .write()
        .unwrap()
        .sync
        .backup_root_ids
        .push(a.clone());
    let forbidden = |_: &Path| panic!("refusal must not revoke scope");
    assert_eq!(
        remove_root(s, a, forbidden).unwrap_err().code,
        "root_in_backup"
    );
    s.settings.write().unwrap().sync.backup_root_ids.clear();
    fs::create_dir(ws.a_dir.join(".clipex_trash")).unwrap();
    write(&ws.a_dir, ".clipex_trash/recoverable", b"trash bytes");
    assert_eq!(
        remove_root(s, a, forbidden).unwrap_err().code,
        "root_trash_not_empty"
    );
    assert_eq!(
        fs::read(ws.a_dir.join(".clipex_trash/recoverable")).unwrap(),
        b"trash bytes"
    );
    assert_eq!(s.db.list_roots().unwrap().len(), 2);
    fs::remove_file(ws.a_dir.join(".clipex_trash/recoverable")).unwrap();
    assert_eq!(
        remove_root(s, a, |_| Err(IpcError::new("injected", "scope error")))
            .unwrap_err()
            .code,
        "injected"
    );
    assert_eq!(s.db.list_roots().unwrap().len(), 2);

    let revoked = RefCell::new(Vec::new());
    remove_root(s, a, |dir| {
        revoked.borrow_mut().push(dir.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(revoked.into_inner(), [ws.a_dir.canonicalize().unwrap()]);
    assert_eq!(s.db.list_roots().unwrap()[0].root_id, *b);
    assert_eq!(s.db.list_roots().unwrap().len(), 1);
    assert_eq!(
        list_folders(s, Some(a.clone())).unwrap_err().code,
        "root_not_found"
    );
    assert_eq!(ws.tree(None), b_order);
    assert_eq!(ws.cards(None, None, None, None), [beta]);
    assert!(ws
        .cards(None, None, Some("unique detached"), None)
        .is_empty());
    assert!(s.db.resolve_asset_path(&alpha, &s.data_dir).is_err());
    let detail = s.db.get_asset_detail(&alpha).unwrap();
    assert_eq!(detail.card.rating, 4);
    assert_eq!(detail.note_body, "unique detached note");
    assert_eq!(detail.tags, ["retained"]);
    assert!(detail.abs_path.is_none());
    assert_eq!(ws.tags(None), [("retained".into(), 0)]);
    assert_eq!(
        fs::read(ws.a_dir.join("Shared/alpha.txt")).unwrap(),
        b"alpha original"
    );
    assert_eq!(
        fs::read(ws.b_dir.join("Shared/beta.txt")).unwrap(),
        b"beta original"
    );
    assert_eq!(
        mount_root(s, &ws.a_dir).unwrap_err().code,
        "root_scope_restart_required"
    );
    assert_eq!(
        mount_root(s, &ws.a_dir.join("Shared")).unwrap_err().code,
        "root_scope_restart_required"
    );
    let reopened = AppState::open(s.data_dir.clone(), None).unwrap();
    assert_eq!(list_folders(&reopened, Some(b.clone())).unwrap(), b_order);
    assert_ne!(mount_root(&reopened, &ws.a_dir).unwrap().root_id, *a);
}
