// 职责：以真实 Rclone 在临时目录验证镜像、归档和恢复隔离。
// 输入：CLIPEX_TEST_RCLONE 指定的侧车、合成文件和只指向本机的加密 alias。
// 输出：生产镜像路径和元数据提交的离线行为断言，不访问云端或真实素材。
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
};
#[path = "stage3_rclone_progress.rs"] mod progress;
use super::{
    mirror_roots::{self, Source, HISTORY, META},
    RcloneStorageProvider,
};
use crate::{
    cancel::CancelToken,
    db::AppDb,
    guard::Guard,
    media::paths,
    models::AppSettings,
    sync::{
        engine::SyncEngine,
        provider::ProviderError,
        proxy::ResolvedProxy,
        snapshots::{self, Snapshot},
        vault::TokenVault,
    },
};

const LIB: &str = "e6306512-075d-4dc5-901c-bb9382f80726";
const DEVICE: &str = "7ceca262-2d2e-4b3c-bcff-fceadc764a98";
const ROOT: &str = "5cbda01a-4cd2-46d6-bd88-6aacb32f6c58";
const SECOND: &str = "ea201b6d-1407-4587-8963-84aeb55c67ee";
const THIRD: &str = "bb203fae-4207-46b1-a3dc-e8182585faed";
const OTHER: &str = "ec3a00cb-36d2-4152-a940-6bc843179ace";
struct Fixture {
    _temp: tempfile::TempDir,
    app: PathBuf,
    remote: PathBuf,
    local: PathBuf,
    provider: RcloneStorageProvider,
    cancel: CancelToken,
}

impl Fixture {
    fn new() -> Option<Self> {
        let exe = PathBuf::from(std::env::var_os("CLIPEX_TEST_RCLONE")?);
        assert!(exe.is_absolute() && exe.is_file());
        let temp = tempfile::Builder::new()
            .prefix("ClipEX 镜像 ")
            .tempdir()
            .unwrap();
        let app = temp.path().join("private");
        let remote = temp.path().join("伪远端");
        let local = temp.path().join("local");
        for path in [&app, &local, &remote] {
            fs::create_dir(path).unwrap();
        }
        let provider = RcloneStorageProvider {
            exe,
            private: app.clone(),
            vault: Arc::new(TokenVault::new(&app)),
            lock: Arc::new(Mutex::new(())),
            active: Mutex::default(),
            proxy: ResolvedProxy::direct(),
            folder: "fixture-only".into(),
            reporter: None,
            local_remote: Some(super::local::Remote::Alias(remote.clone())),
        };
        Some(Self {
            _temp: temp,
            app,
            remote,
            local,
            provider,
            cancel: CancelToken::new(),
        })
    }

    fn plan(&self, roots: &[(&str, &Path)]) -> Result<Vec<Source>, ProviderError> {
        let keys: Vec<_> = roots
            .iter()
            .map(|(_, p)| paths::path_key(p).unwrap())
            .collect();
        let mounted: Vec<_> = roots
            .iter()
            .zip(&keys)
            .map(|(&(id, path), key)| (id, path.to_str().unwrap(), key.as_str()))
            .collect();
        let ids: Vec<_> = roots.iter().map(|(id, _)| id.to_string()).collect();
        mirror_roots::preflight_paths(&mounted, &ids, &self.app, &self.cancel)
    }

    fn backup(&self, roots: &[(&str, &Path)]) {
        let plan = self.plan(roots).unwrap();
        self.provider
            .backup_mirrors(LIB, &plan, &self.cancel)
            .unwrap();
    }

    fn engine(&self, dir: &Path) -> SyncEngine {
        fs::create_dir_all(dir).unwrap();
        let settings = AppSettings::default();
        let engine = SyncEngine::new(
            Arc::new(AppDb::open(&dir.join("library.db")).unwrap()),
            Arc::new(RwLock::new(settings.clone())),
            Arc::new(Guard::new(settings)),
            dir.to_owned(),
            None,
            DEVICE.into(),
        );
        fs::create_dir_all(&engine.private).unwrap();
        engine
    }
}

fn put(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

#[test]
fn mirror_unicode_tree_and_committed_snapshot() {
    let Some(f) = Fixture::new() else { return };
    let root = f.local.join("原 片☃");
    let rel = "剪辑/二级/原名 α 01.PNG";
    put(&root.join(rel), b"media");
    fs::create_dir(root.join("空目录")).unwrap();
    for name in [
        "Desktop.INI",
        "Thumbs.db",
        ".DS_Store",
        "~$Doc.png",
        "work.TMP",
        ".clipex-hints",
        "private.sqlite",
        "library.db-wal",
        "oauth_tokens.bin",
        ".clipex-dir/cover.png",
    ] {
        put(&root.join(name), b"excluded");
    }
    let engine = f.engine(&f.app);
    let snapshot = Snapshot::export(&engine, LIB, &Default::default()).unwrap();
    f.backup(&[(ROOT, &root)]);
    snapshot.upload(&f.provider, &f.cancel).unwrap();
    let mirror = f.remote.join("原 片☃");
    assert_eq!(fs::read(mirror.join(rel)).unwrap(), b"media");
    assert!(mirror.join("空目录").is_dir());
    assert_eq!(fs::read_dir(&mirror).unwrap().count(), 2);
    let meta = f.remote.join(META).join(LIB);
    assert!(meta.join("roots_manifest.json").is_file());
    let device = meta.join("metadata").join(DEVICE);
    let names: Vec<_> = fs::read_dir(device)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(names.len(), 2);
    let commit = names
        .iter()
        .find(|p| p.extension().unwrap() == "commit")
        .unwrap();
    assert!(commit.with_extension("json").is_file());
    assert!(!f.remote.join(LIB).exists());
    let target = f.engine(&f.app.join("second-engine"));
    snapshots::download(&target, &f.provider, LIB, &Default::default(), &f.cancel).unwrap();
}

#[test]
fn mirror_tracks_moved_and_renamed_bytes() {
    let Some(f) = Fixture::new() else { return };
    let root = f.local.join("影片");
    let old = root.join("原目录/旧片.mp4");
    put(&old, b"identical content");
    f.backup(&[(ROOT, &root)]);
    let next = "新目录/新片.mp4";
    fs::create_dir(root.join("新目录")).unwrap();
    fs::rename(old, root.join(next)).unwrap();
    f.backup(&[(ROOT, &root)]);
    let live = f.remote.join("影片");
    assert_eq!(fs::read(live.join(next)).unwrap(), b"identical content");
    assert!(!live.join("原目录/旧片.mp4").exists());
    assert!(
        !f.remote.join(HISTORY).exists(),
        "pure rename must not re-upload and archive old path"
    );
}

#[test]
fn mirror_archives_replaced_and_removed_exact_bytes() {
    let Some(f) = Fixture::new() else { return };
    let root = f.local.join("图像");
    let changed = "子目录/改.png";
    put(&root.join(changed), b"old");
    put(&root.join("删.png"), b"remove me");
    f.backup(&[(ROOT, &root)]);
    put(&root.join(changed), b"NEW");
    fs::remove_file(root.join("删.png")).unwrap();
    f.backup(&[(ROOT, &root)]);
    let history = f.remote.join(HISTORY);
    let first = fs::read_dir(&history).unwrap().next().unwrap().unwrap();
    let stamp = first.file_name().into_string().unwrap();
    assert_eq!(stamp.len(), 17);
    assert_eq!(&stamp[10..11], "_");
    let old = first.path().join("图像");
    assert_eq!(fs::read(old.join(changed)).unwrap(), b"old");
    assert_eq!(fs::read(old.join("删.png")).unwrap(), b"remove me");
    assert_eq!(
        fs::read(f.remote.join("图像").join(changed)).unwrap(),
        b"NEW"
    );
    assert!(!f.remote.join("图像/删.png").exists());
    put(&root.join(changed), b"NEWER");
    f.backup(&[(ROOT, &root)]);
    assert_eq!(fs::read_dir(history).unwrap().count(), 2);
    assert_eq!(fs::read(old.join(changed)).unwrap(), b"old");
}

#[test]
fn mirror_disambiguates_roots_and_missing_source_cannot_clear_cloud() {
    let Some(f) = Fixture::new() else { return };
    let a = f.local.join("a/Photos");
    let b = f.local.join("b/photos");
    let reserved = f.local.join(META);
    put(&a.join("old.png"), b"one");
    put(&b.join("b.png"), b"two");
    put(&reserved.join("c.png"), b"three");
    let roots = [
        (ROOT, a.as_path()),
        (SECOND, b.as_path()),
        (THIRD, reserved.as_path()),
    ];
    f.backup(&roots);
    let pristine = f.remote.join("Photos_5cbda0/old.png");
    assert_eq!(fs::read(&pristine).unwrap(), b"one");
    assert_eq!(
        fs::read(f.remote.join("photos_ea201b/b.png")).unwrap(),
        b"two"
    );
    assert_eq!(
        fs::read(f.remote.join("_ClipEX_Meta_bb203f/c.png")).unwrap(),
        b"three"
    );
    let plan = f.plan(&roots).unwrap();
    fs::remove_file(a.join("old.png")).unwrap();
    fs::remove_file(b.join("b.png")).unwrap();
    fs::remove_dir(&b).unwrap();
    assert!(matches!(
        f.plan(&roots),
        Err(ProviderError::BackupRootUnavailable)
    ));
    assert!(matches!(
        f.provider.backup_mirrors(LIB, &plan, &f.cancel),
        Err(ProviderError::BackupRootUnavailable)
    ));
    assert_eq!(fs::read(pristine).unwrap(), b"one");
    assert!(!f.remote.join(HISTORY).exists());
}

#[test]
fn mirror_restore_uses_manifest_and_never_overwrites() {
    let Some(f) = Fixture::new() else { return };
    let root = f.local.join("素材");
    put(&root.join("分级/保留.png"), b"remote version");
    put(&root.join("分级/拉取.mov"), b"fetch me");
    f.backup(&[(ROOT, &root)]);
    for outside in [
        "陌生目录/不要.png".into(),
        format!("{HISTORY}/2000-01-01_000000/素材/不要.png"),
        format!("{META}/{LIB}/bisync/other/不要.png"),
        format!("{LIB}/media/不要.png"),
    ] {
        put(&f.remote.join(outside), b"outside manifest");
    }
    let dest = f.local.join("恢复");
    let retain = dest.join("素材/分级/保留.png");
    put(&retain, b"local version");
    let mounted = std::slice::from_ref(&root);
    assert!(!f
        .provider
        .restore_mirrors(&f.app, OTHER, &dest, mounted, &f.cancel)
        .unwrap());
    assert!(matches!(
        f.provider
            .restore_mirrors(&f.app, LIB, &root, mounted, &f.cancel),
        Err(ProviderError::InvalidPath)
    ));
    assert!(f
        .provider
        .restore_mirrors(&f.app, LIB, &dest, mounted, &f.cancel)
        .unwrap());
    assert_eq!(fs::read(retain).unwrap(), b"local version");
    assert_eq!(
        fs::read(dest.join("素材/分级/拉取.mov")).unwrap(),
        b"fetch me"
    );
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
    assert!(!dest.join("素材/不要.png").exists());
    let source = root.join("分级/保留.png");
    assert_eq!(fs::read(source).unwrap(), b"remote version");
}
