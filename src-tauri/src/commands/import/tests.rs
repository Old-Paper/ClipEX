// 职责：离线验证原生拖放授权、导入行为和路径安全条件。
// 输入：临时媒体目录、AppState 和不会更改实际协议权限的测试替身。
// 输出：对挂载、复制、冲突、索引及拒绝分支的可重复断言。
use super::*;
use crate::{asset_scope::DirectoryAllower, models::AssetCardQuery};
use std::{fs, path::Path};

struct NoopScope;
impl DirectoryAllower for NoopScope {
    fn allow_recursive(&self, _: &Path) -> Result<(), IpcError> {
        Ok(())
    }
}

struct Fixture {
    state: AppState,
    _temp: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    child: PathBuf,
    root_id: String,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let private = base.join("private");
        fs::create_dir_all(private.join("thumbs")).unwrap();
        let state = AppState::open(private, None).unwrap();
        let root = base.join("mount");
        let child = root.join("child");
        fs::create_dir_all(&child).unwrap();
        let root_id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
        Self {
            state,
            _temp: temp,
            base,
            root,
            child,
            root_id,
        }
    }

    fn run(&self, paths: &[&Path], target: Option<&Path>) -> Result<ImportDropResult, IpcError> {
        let paths: Vec<_> = paths
            .iter()
            .map(|p| p.to_str().unwrap().to_string())
            .collect();
        service::import(
            &self.state,
            &NoopScope,
            &paths,
            target.map(|p| p.to_str().unwrap()),
        )
    }
}

#[test]
fn provenance_matches_only_exact_fresh_native_list_and_is_one_shot() {
    let grant = DropGrant::default();
    let now = Instant::now();
    let path = "sample.png".to_owned();
    assert!(!grant.claim(std::slice::from_ref(&path), now));
    grant.record(&[PathBuf::from(&path)], now);
    assert!(!grant.claim(&["other.png".into()], now));
    assert!(grant.claim(std::slice::from_ref(&path), now));
    assert!(!grant.claim(std::slice::from_ref(&path), now));
    grant.record(&[PathBuf::from(&path)], now);
    assert!(!grant.claim(
        std::slice::from_ref(&path),
        now + GRANT_TTL + Duration::from_secs(1)
    ));
    grant.record(&[PathBuf::from(&path)], now);
    grant.clear();
    assert!(!grant.claim(&[path], now));
}

#[test]
fn mount_zero_copy_and_mixed_no_target_does_not_mutate() {
    let fx = Fixture::new();
    let folder = fx.base.join("incoming");
    fs::create_dir(&folder).unwrap();
    let file = fx.base.join("separate.png");
    let image = folder.join("clip.png");
    fs::write(&file, b"test").unwrap();
    fs::write(&image, b"sample").unwrap();
    let error = fx.run(&[&folder, &file], None).unwrap_err();
    assert_eq!(
        error.message,
        "未指定导入目标。请打开目标文件夹后拖到主工作区，或直接拖到左侧目录行。"
    );
    assert_eq!(fx.state.db.list_roots().unwrap().len(), 1);

    let result = fx.run(&[&folder, &file], Some(&fx.root)).unwrap();
    assert_eq!((result.mounted, result.copied, result.skipped), (1, 1, 0));
    assert_eq!(result.mounted_root_ids.len(), 1);
    assert_eq!(fx.state.db.list_roots().unwrap().len(), 2);
    assert!(!fx.root.join("incoming").exists());
    assert_eq!(fs::read(image).unwrap(), b"sample");
    assert_eq!(fs::read(fx.root.join("separate.png")).unwrap(), b"test");
    let another = fx.base.join("another");
    fs::create_dir(&another).unwrap();
    assert_eq!(fx.run(&[&another], None).unwrap().mounted, 1);
    assert_eq!(fx.run(&[&another], None).unwrap().skipped, 1);
}

#[test]
fn copies_nested_subtree_and_renames_conflicts_without_overwriting() {
    let fx = Fixture::new();
    let incoming = fx.base.join("day.one");
    fs::create_dir_all(incoming.join("nested")).unwrap();
    fs::write(incoming.join("nested/clip.png"), b"clip").unwrap();
    fs::create_dir(fx.child.join("day.one")).unwrap();
    let img = fx.base.join("same.png");
    fs::write(&img, b"source").unwrap();
    fs::write(fx.child.join("same.png"), b"existing").unwrap();
    let result = fx.run(&[&incoming, &img], Some(&fx.child)).unwrap();
    assert_eq!(
        (
            result.mounted,
            result.copied,
            result.renamed,
            result.skipped
        ),
        (0, 2, 2, 0)
    );
    assert_eq!(
        fs::read(fx.child.join("day.one (1)/nested/clip.png")).unwrap(),
        b"clip"
    );
    assert_eq!(fs::read(fx.child.join("same (1).png")).unwrap(), b"source");
    assert_eq!(fs::read(fx.child.join("same.png")).unwrap(), b"existing");
    assert!(incoming.is_dir());
    assert!(img.is_file());
    let cards = fx
        .state
        .db
        .list_asset_cards(AssetCardQuery {
            root_id: Some(fx.root_id.clone()),
            limit: 20,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(cards.total, 3);
}

#[test]
fn refuses_private_outside_same_and_recursive_destinations() {
    let fx = Fixture::new();
    let file = fx.child.join("clip.png");
    fs::write(&file, b"safe").unwrap();
    let unrelated = fx.base.join("mount-other");
    fs::create_dir(&unrelated).unwrap();
    for invalid in [&unrelated, &fx.state.data_dir] {
        assert_eq!(
            fx.run(&[&file], Some(invalid)).unwrap_err().code,
            "import_invalid_target"
        );
    }
    let secret = fx.state.data_dir.join("device_id");
    let report = fx
        .run(&[&secret, &file, &fx.root], Some(&fx.child))
        .unwrap();
    assert_eq!((report.copied, report.skipped), (0, 3));
    assert_eq!(fs::read(&file).unwrap(), b"safe");
    assert!(!fx.child.join("device_id").exists());
    assert!(!fx.child.join("clip (1).png").exists());
}

#[test]
fn dropped_sidecars_and_metadata_subtree_are_skipped_before_copy_or_mount() {
    let fx = Fixture::new();
    let incoming = fx.base.join("incoming");
    let meta = incoming.join(".bF");
    fs::create_dir_all(&meta).unwrap();
    let internal_file = meta.join("inside.mp4");
    fs::write(&internal_file, b"metadata").unwrap();
    fs::write(incoming.join("clip.PkF"), b"cache").unwrap();
    fs::write(incoming.join("video.mp4"), b"clip").unwrap();
    let top = fx.base.join("ThUmbS.DB");
    fs::write(&top, b"cache").unwrap();

    let report = fx.run(&[&top, &meta, &internal_file], None).unwrap();
    assert_eq!((report.mounted, report.copied, report.skipped), (0, 0, 3));
    let report = fx
        .run(&[&incoming, &top, &internal_file], Some(&fx.child))
        .unwrap();
    assert_eq!((report.mounted, report.copied, report.skipped), (0, 1, 4));
    assert!(!fx.child.join("incoming/.bF").exists());
    assert!(!fx.child.join("incoming/clip.PkF").exists());
    assert!(!fx.child.join("ThUmbS.DB").exists());
    assert!(!fx.child.join("inside.mp4").exists());
    assert_eq!(
        fs::read(fx.child.join("incoming/video.mp4")).unwrap(),
        b"clip"
    );
    assert_eq!(fs::read(internal_file).unwrap(), b"metadata");
}

#[cfg(windows)]
#[test]
fn windows_rejects_junctions_reserved_names_and_alternate_data_streams() {
    let fx = Fixture::new();
    let outside = fx.base.join("outside");
    fs::create_dir(&outside).unwrap();
    let file = outside.join("clip.png");
    fs::write(&file, b"not redirected").unwrap();
    let link = fx.child.join("shortcut");
    let status = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&link)
        .arg(&outside)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        fx.run(&[&file], Some(&link)).unwrap_err().code,
        "import_invalid_target"
    );
    let report = fx
        .run(
            &[
                &link.join("clip.png"),
                &outside.join("clip.png:stream"),
                &outside.join("NUL.txt"),
            ],
            Some(&fx.child),
        )
        .unwrap();
    assert_eq!((report.copied, report.skipped), (0, 3));
    assert!(!fx.child.join("clip.png").exists());
}
