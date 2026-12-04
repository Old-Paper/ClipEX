// 职责：复现普通 Rclone 媒体冲突与三种处置后的双端内容及挂载索引。
// 输入：显式提供的真实 Windows Rclone 和独占临时目录。
// 输出：无网络、无真实资产的 Gate B 回归结果。
use super::*;
use crate::{
    media,
    models::{BisyncState, SyncMediaConflictChoice as Choice, SyncMediaConflictResolution},
    state::AppState,
    sync::rclone::RcloneStorageProvider,
};

#[test]
fn real_rclone_media_conflict_resolutions() {
    let Some(exe) = std::env::var_os("CLIPEX_TEST_RCLONE").map(PathBuf::from) else {
        return;
    };
    assert!(exe.is_absolute() && exe.is_file());
    for choice in [Choice::KeepLocal, Choice::KeepRemote, Choice::KeepBoth] {
        let temp = tempfile::Builder::new()
            .prefix("clipex-conflict-")
            .tempdir()
            .unwrap();
        let app_data = temp.path().join("app");
        let exchange_local = temp.path().join("exchange");
        let exchange_remote = temp.path().join("remote");
        let mounted = temp.path().join("mounted");
        for path in [&app_data, &exchange_local, &exchange_remote, &mounted] {
            fs::create_dir(path).unwrap();
        }
        let state = AppState::open(app_data.clone(), None).unwrap();
        let root = state.db.add_root(&mounted, &app_data).unwrap();
        let engine = &state.sync;
        let pair = uuid::Uuid::new_v4().to_string();
        {
            let mut settings = state.settings.write().unwrap();
            settings.sync.exchange_pair_id = Some(pair);
            settings.sync.exchange_dir = Some(exchange_local.to_str().unwrap().into());
        }
        fs::create_dir_all(&engine.private).unwrap();
        let provider =
            RcloneStorageProvider::local_bisync_alias(&exe, &engine.private, &exchange_remote)
                .unwrap();
        let cancel = CancelToken::new();
        let exchange = engine.conflict_exchange().unwrap().unwrap();
        let remote = exchange_remote.join(format!(
            "{}/{}/bisync/{}",
            crate::sync::rclone::mirror_roots::META,
            exchange.library,
            exchange.pair.id
        ));
        const FOLDER: &str = "目录 中文";
        const CLIP: &str = "片段 名.wav";
        let relative_path = format!("{FOLDER}/{CLIP}");
        for endpoint in [&exchange_local, &remote, &mounted] {
            fs::create_dir_all(endpoint.join(FOLDER)).unwrap();
            if endpoint != &mounted {
                fs::write(endpoint.join("anchor.wav"), b"unchanged").unwrap();
                fs::write(endpoint.join(&relative_path), b"initial").unwrap();
            }
        }
        let scope = provider
            .bisync_scope(
                &app_data,
                &exchange.library,
                &exchange.pair,
                &exchange.mounted,
            )
            .unwrap();
        let health = scope.state().unwrap();
        assert_eq!(health.state, BisyncState::NeedsInit);
        provider
            .prepare_bisync_scope(&scope, health.state, &health.fingerprint, &cancel)
            .unwrap();
        let local_version = b"local-audio";
        let remote_version = b"remote-audio-version";
        fs::write(exchange_local.join(&relative_path), local_version).unwrap();
        fs::write(remote.join(&relative_path), remote_version).unwrap();
        provider
            .bisync(
                &app_data,
                &exchange.library,
                &exchange.pair,
                &exchange.mounted,
                &cancel,
            )
            .unwrap();
        let conflicts = engine.list_conflict_namespace(&exchange, "").unwrap();
        assert_eq!(conflicts.len(), 1);
        let conflict = &conflicts[0];
        assert_eq!(conflict.relative_path, relative_path);
        let request = SyncMediaConflictResolution {
            id: conflict.id.clone(),
            root_id: root.root_id.clone(),
            choice: Some(choice),
        };
        let target = mounted.join(&relative_path);
        fs::write(&target, b"unrelated").unwrap();
        let err = engine
            .resolve_conflict_with(&state, &exchange, &provider, &request, &cancel)
            .unwrap_err();
        assert_eq!(err.code, "media_conflict_target_exists");
        assert_eq!(fs::read(&target).unwrap(), b"unrelated");
        fs::write(&target, local_version).unwrap();
        media::scan_root_fast(&state, &root.root_id, false, &cancel).unwrap();
        let canonical = fs::canonicalize(&mounted).unwrap().join(&relative_path);
        let key = media::paths::path_key(&canonical).unwrap();
        let indexed = || state.db.live_prior(&root.root_id, &key).unwrap().unwrap();
        let id = indexed().id;
        // An unrelated same-length edit is not implicitly propagated by resolving one conflict.
        let anchor = exchange_local.join("anchor.wav");
        fs::write(&anchor, b"different").unwrap();
        let err = engine
            .resolve_conflict_with(&state, &exchange, &provider, &request, &cancel)
            .unwrap_err();
        assert_eq!(err.code, "media_conflict_exchange_changed");
        assert_eq!(fs::read(remote.join("anchor.wav")).unwrap(), b"unchanged");
        assert!(!remote.join(&relative_path).exists());
        fs::write(&anchor, b"unchanged").unwrap();
        engine
            .resolve_conflict_with(&state, &exchange, &provider, &request, &cancel)
            .unwrap();
        let expected: &[u8] = if choice == Choice::KeepRemote {
            remote_version
        } else {
            local_version
        };
        let alternate = format!(
            "{FOLDER}/片段 名.clipex-kept-remote-{}.wav",
            &conflict.id[..12]
        );
        for endpoint in [&exchange_local, &remote, &mounted] {
            assert_eq!(fs::read(endpoint.join(&relative_path)).unwrap(), expected);
            assert!(!endpoint.join(FOLDER).join(&conflict.local_name).exists());
            assert!(!endpoint.join(FOLDER).join(&conflict.remote_name).exists());
            if choice == Choice::KeepBoth {
                assert_eq!(fs::read(endpoint.join(&alternate)).unwrap(), remote_version);
            } else {
                assert!(!endpoint.join(&alternate).exists());
            }
        }
        assert_eq!(indexed().id, id);
        assert_eq!(indexed().stamp.size as usize, expected.len());
        assert!(engine
            .list_conflict_namespace(&exchange, "")
            .unwrap()
            .is_empty());
        let stale = engine
            .resolve_conflict_with(&state, &exchange, &provider, &request, &cancel)
            .unwrap_err();
        assert_eq!(stale.code, "media_conflict_stale");
    }
}
