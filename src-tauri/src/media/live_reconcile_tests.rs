// 职责：验证单路径通知与遗漏通知后的挂载根对账。
// 输入：隔离 SQLite、少量生成的 PNG 与真实文件系统变更。
// 输出：在线位置、UUID、用户编辑及补齐缓存的回归断言。
use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{apply, reconcile_root, Change};
use crate::{
    cancel::CancelToken,
    folders,
    media::{
        enrichment_work::{self, Outcome},
        fingerprint::fast_fingerprint,
        live_events::MediaMetadataUpdate,
    },
    models::{AssetRights, LicenseStatus, NoteWriteResult, SaveAssetRightsRequest, ThumbStatus},
    state::AppState,
};

struct Library {
    state: AppState,
    root: PathBuf,
    id: String,
    _temp: tempfile::TempDir,
}

impl Library {
    fn new() -> Self {
        let temp = tempfile::Builder::new()
            .prefix("clipex-live-")
            .tempdir()
            .unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("library");
        fs::create_dir(&root).unwrap();
        let state = AppState::open(base.join("data"), None).unwrap();
        let id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
        Self {
            state,
            root,
            id,
            _temp: temp,
        }
    }

    fn notify(&self, rel: &str, from: Option<&str>) -> Change {
        apply(
            &self.state,
            &self.root.join(rel),
            from.map(|p| self.root.join(p)).as_deref(),
        )
        .unwrap()
    }

    fn add(&self, rel: &str, width: u32, height: u32, seed: u8) -> String {
        png(&self.root.join(rel), width, height, seed);
        let Change::Metadata(event) = self.notify(rel, None) else {
            panic!("expected insertion for {rel}");
        };
        assert_eq!(event.root_id, self.id);
        assert_eq!(event.rel_path, rel);
        assert!(event.inserted);
        assert_eq!(event.thumb_status, ThumbStatus::Pending);
        event.asset_id
    }

    fn reconcile(&self) {
        let root = reconcile_root(&self.state, &self.root, &CancelToken::new()).unwrap();
        assert_eq!(root.as_deref(), Some(self.id.as_str()));
    }

    fn rows(&self) -> Vec<crate::db::index::Indexed> {
        self.state.db.scan_snapshot().unwrap()
    }

    fn row(&self, id: &str) -> crate::db::index::Indexed {
        self.rows().into_iter().find(|row| row.id == id).unwrap()
    }

    fn location(&self, id: &str) -> (String, bool) {
        let row = self.row(id);
        (row.rel_path, row.missing)
    }

    fn online_id(&self, rel: &str) -> Option<String> {
        self.rows()
            .into_iter()
            .find(|row| row.root_id == self.id && row.rel_path == rel && !row.missing)
            .map(|row| row.id)
    }

    fn enrich(&self, id: &str) -> MediaMetadataUpdate {
        let Outcome::Published(event) = enrichment_work::run(&self.state, id, &CancelToken::new())
        else {
            panic!("expected enrichment for {id}");
        };
        assert_eq!(event.asset_id, id);
        assert_eq!(event.thumb_status, ThumbStatus::Ready);
        event
    }

    fn save_edits(&self, id: &str) -> (AssetRights, i64) {
        let db = &self.state.db;
        let device = &self.state.device_id;
        db.set_asset_rating(vec![id.to_owned()], 4, device).unwrap();
        db.set_asset_tags(id, vec!["approved".into()], device)
            .unwrap();
        let NoteWriteResult::Saved(note) = db
            .upsert_note(id, "handwritten".into(), None, device)
            .unwrap()
        else {
            panic!("expected saved note");
        };
        let rights = db
            .save_asset_rights(
                SaveAssetRightsRequest {
                    asset_id: id.to_owned(),
                    license_status: LicenseStatus::AttributionRequired,
                    author_name: "Test author".into(),
                    certificate_text: Some("Original certificate".into()),
                    ..SaveAssetRightsRequest::default()
                },
                device,
            )
            .unwrap();
        (rights, note.updated_at)
    }

    fn assert_edits(&self, id: &str, edits: (AssetRights, i64)) {
        let db = &self.state.db;
        let detail = db.get_asset_detail(id).unwrap();
        assert_eq!(detail.card.rating, 4);
        assert_eq!(detail.tags, ["approved"]);
        assert_eq!(detail.note_body, "handwritten");
        assert_eq!(detail.note_updated_at, Some(edits.1));
        assert_eq!(db.get_asset_rights(id).unwrap(), Some(edits.0));
    }
}

fn png(path: &Path, width: u32, height: u32, seed: u8) {
    image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([x.wrapping_mul(y) as u8, x as u8 ^ seed, y as u8])
    })
    .save_with_format(path, image::ImageFormat::Png)
    .unwrap();
}

#[test]
fn create_and_delete_are_visible_and_duplicate_notifications_are_noops() {
    let lib = Library::new();
    let id = lib.add("gone.png", 8, 4, 20);
    assert_eq!(lib.online_id("gone.png").as_deref(), Some(id.as_str()));
    assert!(matches!(lib.notify("gone.png", None), Change::None));

    fs::remove_file(lib.root.join("gone.png")).unwrap();
    assert!(matches!(lib.notify("gone.png", None), Change::Root(root) if root == lib.id));
    assert_eq!(lib.location(&id), ("gone.png".into(), true));
    assert!(matches!(lib.notify("gone.png", None), Change::None));
    assert_eq!(lib.rows().len(), 1);
}

#[test]
fn verified_external_rename_preserves_identity_and_all_user_edits() {
    let lib = Library::new();
    let id = lib.add("before.png", 8, 4, 20);
    lib.enrich(&id);
    let fingerprint = lib.row(&id).fingerprint;
    let edits = lib.save_edits(&id);

    fs::rename(lib.root.join("before.png"), lib.root.join("after.png")).unwrap();
    assert!(
        matches!(lib.notify("after.png", Some("before.png")), Change::Root(root) if root == lib.id)
    );
    assert_eq!(lib.location(&id), ("after.png".into(), false));
    assert!(lib.online_id("before.png").is_none());
    lib.enrich(&id);
    assert_eq!(lib.row(&id).fingerprint, fingerprint);
    lib.assert_edits(&id, edits);
    assert_eq!(lib.rows().len(), 1);
}

#[test]
fn same_path_replacement_keeps_edits_and_refreshes_derived_metadata() {
    let lib = Library::new();
    let id = lib.add("clip.png", 8, 4, 20);
    let before = lib.enrich(&id);
    let edits = lib.save_edits(&id);
    let old_fingerprint = lib.row(&id).fingerprint;
    let path = lib.root.join("clip.png");
    let old_size = fs::metadata(&path).unwrap().len();
    let staging = lib.root.join("clip.png.part");
    png(&staging, 47, 23, 90);
    fs::rename(&staging, &path).unwrap();

    assert!(matches!(lib.notify("clip.png", None), Change::Root(root) if root == lib.id));
    let pending = lib.state.db.get_asset_detail(&id).unwrap().card;
    assert_eq!(pending.thumb_status, Some(ThumbStatus::Pending));
    assert!(pending.thumb_rel_path.is_none());

    let after = lib.enrich(&id);
    assert_eq!((after.width, after.height), (Some(47), Some(23)));
    assert_ne!(after.thumb_rel_path, before.thumb_rel_path);
    let resolved = lib
        .state
        .db
        .resolve_asset_path(&id, &lib.state.data_dir)
        .unwrap();
    let size = fs::metadata(&path).unwrap().len();
    assert_ne!(size, old_size);
    assert_eq!(resolved.size_bytes, size.to_string());
    assert!(Path::new(&resolved.thumb_abs_path.unwrap()).is_file());
    let fingerprint = lib.row(&id).fingerprint;
    assert_ne!(fingerprint, old_fingerprint);
    assert_eq!(fingerprint, fast_fingerprint(&path).unwrap());
    lib.assert_edits(&id, edits);
    assert_eq!(lib.rows().len(), 1);
}

#[test]
fn app_move_and_trash_already_committed_are_not_reapplied() {
    let lib = Library::new();
    let id = lib.add("clip.png", 8, 4, 20);
    lib.enrich(&id);
    fs::create_dir(lib.root.join("organized")).unwrap();
    let receipts = folders::move_assets_recorded(
        &lib.state,
        &lib.id,
        std::slice::from_ref(&id),
        "organized",
        false,
    )
    .unwrap();
    let [receipt] = receipts.as_slice() else { panic!("expected one move receipt") };
    assert_eq!(receipt.asset_id, id);
    let moved = "organized/clip.png";
    for _ in 0..2 {
        assert!(matches!(lib.notify("clip.png", None), Change::None));
        assert!(matches!(lib.notify(moved, Some("clip.png")), Change::None));
        assert!(matches!(lib.notify(moved, None), Change::None));
    }
    assert_eq!(lib.location(&id), (moved.into(), false));

    let result = folders::trash_assets(&lib.state, vec![id.clone()]).unwrap();
    assert_eq!(result.affected, 1, "{:?}", result.warnings);
    let (archived, missing) = lib.location(&id);
    assert!(missing && folders::is_trash_location(&archived));
    for _ in 0..2 {
        assert!(matches!(lib.notify(moved, None), Change::None));
        assert!(matches!(lib.notify(&archived, Some(moved)), Change::None));
        assert!(matches!(lib.notify(&archived, None), Change::None));
    }
    assert_eq!(lib.location(&id), (archived, true));
    assert_eq!(lib.rows().len(), 1);
}

#[test]
fn delayed_remove_at_recreated_path_observes_the_current_file() {
    let lib = Library::new();
    let id = lib.add("recreated.png", 8, 4, 20);
    lib.enrich(&id);
    let path = lib.root.join("recreated.png");
    fs::remove_file(&path).unwrap();
    png(&path, 25, 12, 79);

    lib.notify("recreated.png", None);
    assert_eq!(lib.location(&id), ("recreated.png".into(), false));
    assert!(matches!(lib.notify("recreated.png", None), Change::None));
    assert_eq!(lib.enrich(&id).width, Some(25));
    assert_eq!(lib.rows().len(), 1);
}

#[test]
fn root_reconcile_recovers_dropped_delete_replace_and_create() {
    let lib = Library::new();
    let gone = lib.add("gone.png", 8, 4, 20);
    let replaced = lib.add("replaced.png", 12, 5, 33);
    lib.enrich(&gone);
    lib.enrich(&replaced);
    fs::remove_file(lib.root.join("gone.png")).unwrap();
    png(&lib.root.join("replaced.png"), 37, 24, 90);
    png(&lib.root.join("new.png"), 15, 9, 15);

    lib.reconcile();
    assert_eq!(lib.location(&gone), ("gone.png".into(), true));
    assert_eq!(lib.location(&replaced), ("replaced.png".into(), false));
    assert_eq!(lib.enrich(&replaced).width, Some(37));
    let new = lib.online_id("new.png").unwrap();
    assert_eq!(lib.enrich(&new).width, Some(15));

    fs::rename(lib.root.join("new.png"), lib.root.join("renamed.png")).unwrap();
    lib.reconcile();
    let staged = lib.online_id("renamed.png").unwrap();
    let result = enrichment_work::run(&lib.state, &staged, &CancelToken::new());
    assert!(matches!(result, Outcome::Rebound(event) if event.asset_id == new));
    assert_eq!(lib.location(&new), ("renamed.png".into(), false));
    assert_eq!(lib.rows().len(), 3);
}
