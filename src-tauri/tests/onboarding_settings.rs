// 职责：验证引导设置的升级兼容、补丁边界和落盘语义。
// 输入：独立临时应用目录、合成挂载根和配置。
// 输出：默认、跳过、完整保存、旧设置更新和重启断言。
use std::{fs, path::Path};

use clipex_lib::{
    folders::remove_root,
    models::{AppSettings, OnboardingPreferences},
    settings,
    state::AppState,
};

fn open(path: &Path) -> AppState {
    AppState::open(path.to_path_buf(), None).unwrap()
}

#[test]
fn skip_preserves_existing_preferences_and_restart_keeps_completion() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    fs::write(
        data.join("config.json"),
        r#"{"close_to_tray":false,"idle_secs":42,"future":{"x":true}}"#,
    )
    .unwrap();
    let state = open(data);
    let mut expected = state.settings.read().unwrap().clone();
    assert!(!expected.onboarding_completed);
    assert!(expected.ignore_sidecar_files);
    assert!(!expected.close_to_tray);
    assert_eq!(expected.idle_secs, 42);
    assert_eq!(expected.extra["future"]["x"], true);

    state.complete_onboarding(None).unwrap();
    expected.onboarding_completed = true;
    assert_eq!(settings::load(data), expected);
    drop(state);
    assert_eq!(*open(data).settings.read().unwrap(), expected);
}

#[test]
fn explicit_choices_are_saved_and_general_updates_cannot_reset_completion() {
    let temp = tempfile::tempdir().unwrap();
    let state = open(temp.path());
    let mut stale = state.settings.read().unwrap().clone();
    assert_eq!(stale, AppSettings::default());
    state
        .complete_onboarding(Some(OnboardingPreferences {
            close_to_tray: false,
            ignore_sidecar_files: false,
        }))
        .unwrap();
    stale.idle_secs = 60;
    let after_choices = settings::load(temp.path());
    assert!(after_choices.onboarding_completed);
    assert!(!after_choices.close_to_tray);
    assert!(!after_choices.ignore_sidecar_files);
    assert_eq!(after_choices.idle_secs, AppSettings::default().idle_secs);

    let saved = state.update_settings(stale).unwrap();
    assert!(saved.onboarding_completed);
    assert!(saved.ignore_sidecar_files);
    assert_eq!(saved.idle_secs, 60);
    assert_eq!(settings::load(temp.path()), saved);
}

#[test]
fn only_legacy_configs_with_mounted_roots_are_grandfathered() {
    for legacy in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("media");
        let data = temp.path().join("data");
        fs::create_dir(&root).unwrap();
        let state = open(&data);
        let mounted = state.db.add_root(&root, &data).unwrap();
        drop(state);
        if legacy {
            fs::write(data.join("config.json"), r#"{"idle_secs":42}"#).unwrap();
        }
        let state = open(&data);
        assert_eq!(state.settings.read().unwrap().onboarding_completed, legacy);
        assert_eq!(settings::load(&data).onboarding_completed, legacy);
        remove_root(&state, &mounted.root_id, |_| Ok(())).unwrap();
        drop(state);
        assert_eq!(
            open(&data).settings.read().unwrap().onboarding_completed,
            legacy
        );
    }
}

#[test]
fn failed_completion_leaves_live_config_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let state = open(temp.path());
    let config = temp.path().join("config.json");
    fs::remove_file(&config).unwrap();
    fs::create_dir(&config).unwrap();
    let result = state.complete_onboarding(Some(OnboardingPreferences {
        close_to_tray: false,
        ignore_sidecar_files: false,
    }));
    assert_eq!(result.unwrap_err().code, "settings_write_failed");
    assert_eq!(*state.settings.read().unwrap(), AppSettings::default());
}
