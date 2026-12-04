// 职责：在独立临时目录中验证双向同步准备及失败时的数据保护。
// 输入：显式指定的真实 Windows Rclone 与合成字节。
// 输出：可重复验证的准备状态、错误代码、两侧内容与私有归档。
use std::{fs, path::Path};

use super::{CancelToken, RcloneStorageProvider, Slot};
use crate::{
    models::{BisyncPreparation as Prep, BisyncReason, BisyncState, SyncAction},
    state::AppState,
};

#[test]
fn isolated_bisync_preparation() {
    let Some(exe) = std::env::var_os("CLIPEX_TEST_RCLONE") else {
        return;
    };
    assert!(Path::new(&exe).is_absolute() && Path::new(&exe).is_file());
    let tmp = tempfile::Builder::new()
        .prefix("clipex-bisync-preparation-")
        .tempdir()
        .unwrap();
    let app = tmp.path().join("app");
    let left = tmp.path().join("exchange");
    let right = tmp.path().join("remote");
    for path in [&app, &left, &right] {
        fs::create_dir(path).unwrap();
    }
    let app = AppState::open(app, None).unwrap();
    let engine = &app.sync;
    let pair = uuid::Uuid::new_v4().to_string();
    let config = {
        let mut settings = app.settings.write().unwrap();
        settings.sync.exchange_pair_id = Some(pair.clone());
        settings.sync.exchange_dir = Some(left.to_str().unwrap().into());
        settings.sync.clone()
    };
    let library = engine.library_id(&config);
    let target = right
        .join("_ClipEX_Meta")
        .join(library)
        .join("bisync")
        .join(&pair);
    fs::create_dir_all(&engine.private).unwrap();
    let provider =
        RcloneStorageProvider::local_bisync_alias(Path::new(&exe), &engine.private, &right)
            .unwrap();
    let health = || engine.bisync_health_with_provider(&provider).unwrap();
    let prepare = |action, token| engine.prepare_bisync_with_provider(action, token, &provider);
    let run = || {
        engine.transfer_with_provider(
            SyncAction::Bisync,
            &config,
            || Ok(&provider),
            &CancelToken::new(),
        )
    };
    assert_eq!(health().state, BisyncState::NeedsInit);
    assert_eq!(run().unwrap_err().code, "needs_init");
    assert!(!target.exists());

    let init = health().confirmation.unwrap();
    let lease = engine.reserve(Slot::Transfer, CancelToken::new()).unwrap();
    assert_eq!(
        prepare(Prep::Initialize, "stale".into()).unwrap_err().code,
        "sync_busy"
    );
    lease.finish(Ok(())).unwrap();
    app.settings.write().unwrap().sync.exchange_pair_id = Some(uuid::Uuid::new_v4().to_string());
    assert_eq!(
        prepare(Prep::Initialize, init.clone()).unwrap_err().code,
        "bisync_confirmation_stale"
    );
    app.settings.write().unwrap().sync.exchange_pair_id = Some(pair);
    fs::write(left.join("clip.wav"), b"original").unwrap();
    fs::write(left.join("not-media.txt"), b"not transferred").unwrap();
    prepare(Prep::Initialize, init).unwrap();
    assert_eq!(health().state, BisyncState::Ready);
    assert!(health().confirmation.is_none());
    assert_eq!(fs::read(target.join("clip.wav")).unwrap(), b"original");
    assert!(!target.join("not-media.txt").exists());
    run().unwrap();

    let exchange = engine.exchange_pair(&config).unwrap();
    let workdir = provider
        .bisync_workdir(&engine.data_dir, library, &exchange, &[])
        .unwrap();
    let listing = fs::read_dir(&workdir)
        .unwrap()
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().ends_with(".path1.lst"))
        .unwrap()
        .path();
    let original = fs::read(&listing).unwrap();
    fs::write(&listing, b"# bisync listing v1 from fabricated\n").unwrap();
    assert_eq!(health().reason, BisyncReason::ListingsIncomplete);
    assert_eq!(run().unwrap_err().code, "needs_recovery");
    let stale = health().confirmation.unwrap();
    fs::write(&listing, &original).unwrap();
    assert_eq!(
        prepare(Prep::Recover, stale).unwrap_err().code,
        "bisync_confirmation_stale"
    );

    let name = listing.file_name().unwrap().to_str().unwrap();
    let lock = workdir.join(format!("{}.lck", name.strip_suffix(".path1.lst").unwrap()));
    fs::write(&lock, b"retained marker").unwrap();
    assert_eq!(health().reason, BisyncReason::Interrupted);
    fs::write(target.join("clip.wav"), b"diverged").unwrap();
    let recover = health().confirmation.unwrap();
    assert_eq!(
        prepare(Prep::Recover, recover.clone()).unwrap_err().code,
        "bisync_preparation_collision"
    );
    assert_eq!(fs::read(left.join("clip.wav")).unwrap(), b"original");
    assert_eq!(fs::read(target.join("clip.wav")).unwrap(), b"diverged");
    assert_eq!(fs::read(&lock).unwrap(), b"retained marker");

    fs::write(target.join("clip.wav"), b"original").unwrap();
    prepare(Prep::Recover, recover).unwrap();
    assert_eq!(health().state, BisyncState::Ready);
    assert!(!lock.exists());
    let archived_marker = fs::read_dir(workdir.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("bisync-archive-")
        })
        .find_map(|entry| {
            fs::read(
                entry
                    .path()
                    .join("previous")
                    .join(lock.file_name().unwrap()),
            )
            .ok()
        });
    assert_eq!(
        archived_marker.as_deref(),
        Some(b"retained marker".as_slice())
    );
    run().unwrap();

    fs::write(workdir.join("unrelated.txt"), b"do not touch").unwrap();
    assert_eq!(health().reason, BisyncReason::UnsafeWorkspace);
    assert!(health().confirmation.is_none());
    assert_eq!(
        fs::read(workdir.join("unrelated.txt")).unwrap(),
        b"do not touch"
    );
}
