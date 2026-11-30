// 职责：在临时库验证同步协调器的守护、单飞和脱敏边界。
// 输入：合成设置、模拟剪辑进程采样和固定测试凭据。
// 输出：无需驱动、账号或联网的协调器回归断言。
use super::*;
use crate::models::{ProxyMode, SyncConfigUpdate};

fn engine(dir: &std::path::Path) -> SyncEngine {
    let settings = AppSettings::default();
    SyncEngine::new(
        Arc::new(AppDb::open(&dir.join("library.db")).unwrap()),
        Arc::new(RwLock::new(settings.clone())),
        Arc::new(Guard::new(settings)),
        dir.to_owned(),
        None,
        uuid::Uuid::new_v4().to_string(),
    )
}

#[test]
fn manual_sync_editor_gate_precedes_connection_and_executable_checks() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let work = engine.guard.begin_work().unwrap();
    engine
        .guard
        .observe_editor_for_test("Adobe Premiere Pro.exe");
    assert!(engine.guard.status().editor_active);
    assert!(work.cancel.is_cancelled());
    for action in [SyncAction::Backup, SyncAction::Bisync, SyncAction::Restore] {
        assert_eq!(engine.trigger(action).unwrap_err().code, "guard_paused");
    }
    assert_eq!(engine.status().state, SyncState::PausedByGuard);
}

#[test]
fn single_flight_uses_supplied_token_and_releases_lease() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let token = CancelToken::new();
    let lease = engine.reserve(Slot::Transfer, token.clone()).unwrap();
    assert_eq!(engine.status().state, SyncState::Syncing);
    assert_eq!(
        engine
            .reserve(Slot::Authorize, CancelToken::new())
            .err()
            .unwrap()
            .code,
        "sync_busy"
    );
    engine.cancel_oauth();
    assert!(!token.is_cancelled());
    engine.cancel_sync();
    assert!(token.is_cancelled());
    assert_eq!(
        lease.finish(check_cancel(&token)).unwrap_err().code,
        "sync_cancelled"
    );
    assert_eq!(engine.status().state, SyncState::Idle);
    assert!(engine.status().last_error.is_none());
}

#[test]
fn folder_order_notification_exposes_committed_revision_before_transfer_ends() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Arc::new(engine(dir.path()));
    let lease = engine.reserve(Slot::Transfer, CancelToken::new()).unwrap();
    assert_eq!(engine.status().folder_order_revision, 0);

    // Polling remains useful even when no window is listening.
    engine.folder_orders_changed();
    assert_eq!(engine.status().folder_order_revision, 1);

    let observed = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::clone(&observed);
    let weak_engine = Arc::downgrade(&engine);
    engine.set_folder_order_sink(Arc::new(move || {
        let status = weak_engine.upgrade().unwrap().status();
        events.lock().unwrap().push(status.folder_order_revision);
    }));
    engine.folder_orders_changed();
    assert_eq!(*observed.lock().unwrap(), [2]);

    lease.finish(Ok(())).unwrap();
    assert_eq!(engine.status().folder_order_revision, 2);
    assert_eq!(*observed.lock().unwrap(), [2]);
}

#[test]
fn backup_without_mounted_selection_reports_preflight_before_using_services() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    for ids in [vec![], vec![uuid::Uuid::new_v4().to_string()]] {
        engine.settings.write().unwrap().sync.backup_root_ids = ids;
        assert_eq!(
            engine.trigger(SyncAction::Backup).unwrap_err().code,
            "backup_roots_required"
        );
        let status = engine.status();
        assert_eq!(status.last_error.unwrap().code, "backup_roots_required");
        assert_eq!(status.last_error_phase, Some(SyncPhase::Preflight));
        assert!(status.current_phase.is_none());
        assert!(status.last_sync_at.is_none());
    }
    let lease = engine.reserve(Slot::Transfer, CancelToken::new()).unwrap();
    assert!(engine.status().last_error_phase.is_none());
    lease.finish(Ok(())).unwrap();
}

#[test]
fn config_update_preserves_other_settings_and_never_serializes_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let mut settings = engine.settings.write().unwrap();
    settings.idle_secs = 900;
    settings.extra.insert(
        "private_extra".into(),
        serde_json::json!({"refresh_token": "synthetic-marker"}),
    );
    drop(settings);
    let update: SyncConfigUpdate = serde_json::from_value(serde_json::json!({
        "mode": "backup", "proxy_mode": "direct", "oauth_client_id": "fixture.apps.googleusercontent.com",
        "oauth_client_secret": "fixture-secret"
    })).unwrap();
    assert_eq!(update.proxy_mode, ProxyMode::Direct);
    let view = engine.update_config(update).unwrap();
    assert!(view.has_client_secret);
    let json = serde_json::to_value(&view).unwrap();
    assert!(json.get("oauth_client_secret").is_none());
    assert!(json.get("refresh_token").is_none());
    let ordinary = crate::sync::config::settings_view(engine.settings.read().unwrap().clone());
    assert_eq!(ordinary.idle_secs, 900);
    let ordinary = serde_json::to_string(&ordinary).unwrap();
    let status = serde_json::to_string(&engine.status()).unwrap();
    for json in [ordinary, status] {
        for value in [
            "refresh_token",
            "access_token",
            "oauth_client_secret",
            "fixture-secret",
            "synthetic-marker",
        ] {
            assert!(!json.contains(value));
        }
    }
    let stored = std::fs::read_to_string(dir.path().join("config.json")).unwrap();
    assert!(!stored.contains("fixture-secret"));
    engine.disconnect_google().unwrap();
    assert!(!engine.config().unwrap().has_client_secret);
    assert!(!dir.path().join("sync/oauth_tokens.bin").exists());
}
