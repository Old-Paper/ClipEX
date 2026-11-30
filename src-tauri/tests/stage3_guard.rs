// 职责：验证纯守护迟滞、闲时判定以及设置持久化回归。
// 输入：合成进程/内存采样与临时 config.json。
// 输出：阈值、迁移、无效配置和原子覆盖的可复现断言。
use std::fs;

use clipex_lib::{
    guard::{
        idle::{elapsed_input_seconds, idle_ready},
        monitor::Monitor,
    },
    models::{AppSettings, MemoryTier},
    settings,
    state::AppState,
};

const GIB: u64 = 1 << 30;

#[test]
fn memory_enters_at_80_and_needs_three_consecutive_below_65() {
    let settings = AppSettings::default();
    let mut state = Monitor::new(&settings);
    let enter = (80 * GIB).div_ceil(100);
    let exit = (65 * GIB).div_ceil(100);
    state.sample_resources(Some(enter - 1), Some(301), Some(24.0), &settings);
    assert!(state.status().idle_ready);
    state.sample_resources(Some(enter), Some(301), Some(24.0), &settings);
    assert!(state.status().memory_shedding && state.status().background_paused);
    assert!(!state.status().idle_ready);
    assert_eq!(state.status().shed_epoch, 1);
    for rss in [exit - 1, exit - 1, exit, exit - 1, exit - 1] {
        state.sample_resources(Some(rss), Some(301), Some(24.0), &settings);
        assert!(state.status().memory_shedding);
    }
    state.sample_resources(Some(exit - 1), Some(301), Some(24.0), &settings);
    assert!(!state.status().background_paused);
    assert_eq!(state.status().shed_epoch, 1);
    assert!(state.status().idle_ready);
}

#[test]
fn editor_enters_on_first_match_and_forces_unlimited_to_one_gib() {
    let settings = AppSettings {
        memory_tier: MemoryTier::Unlimited,
        ..Default::default()
    };
    let mut state = Monitor::new(&settings);
    assert_eq!(state.status().effective_limit_mb, None);
    state.sample_editor(Some("AfterFX.exe".into()), &settings);
    assert_eq!(state.status().effective_limit_mb, Some(1024));
    assert_eq!(state.status().memory_tier, MemoryTier::Unlimited);
    assert!(state.status().editor_active && state.status().background_paused);
    assert_eq!(
        state.status().active_editor_name.as_deref(),
        Some("AfterFX.exe")
    );
    assert_eq!(state.status().shed_epoch, 1);
    state.sample_editor(None, &settings);
    assert!(state.status().editor_active);
    state.sample_editor(None, &settings);
    assert!(!state.status().editor_active);
    assert!(!state.status().background_paused);
    assert_eq!(state.status().active_editor_name, None);
    assert_eq!(state.status().effective_limit_mb, None);
}

#[test]
fn idle_requires_all_four_signals_and_handles_tick_wrap() {
    assert!(idle_ready(false, false, Some(300), Some(24.99), 300));
    assert!(!idle_ready(true, false, Some(300), Some(24.99), 300));
    assert!(!idle_ready(false, true, Some(300), Some(24.99), 300));
    assert!(!idle_ready(false, false, Some(299), Some(24.99), 300));
    assert!(!idle_ready(false, false, Some(300), Some(25.0), 300));
    assert!(!idle_ready(false, false, None, Some(0.0), 300));
    assert!(!idle_ready(false, false, Some(300), None, 300));
    assert_eq!(elapsed_input_seconds(1500, u32::MAX - 499), 2);
}

#[test]
fn missing_empty_and_corrupt_config_use_defaults() {
    let data = tempfile::tempdir().unwrap();
    assert_eq!(settings::load(data.path()), AppSettings::default());
    for bytes in ["", r#"{"close_to_tray":"#, r#"{"memory_tier":"wrong"}"#] {
        fs::write(data.path().join("config.json"), bytes).unwrap();
        assert_eq!(settings::load(data.path()), AppSettings::default());
    }
}

#[test]
fn invalid_updates_leave_saved_config_intact() {
    let data = tempfile::tempdir().unwrap();
    let expected = AppSettings::default();
    settings::save(data.path(), &expected).unwrap();
    for idle_secs in [29, 3601] {
        let invalid = AppSettings {
            idle_secs,
            ..expected.clone()
        };
        assert_eq!(
            settings::save(data.path(), &invalid).unwrap_err().code,
            "invalid_settings"
        );
    }
    for blacklist in [
        vec![" "],
        vec!["a.exe", " A.EXE "],
        vec![r"C:\Tools\App.exe"],
    ] {
        let invalid = AppSettings {
            blacklist_processes: blacklist.into_iter().map(str::to_owned).collect(),
            ..expected.clone()
        };
        assert_eq!(
            settings::save(data.path(), &invalid).unwrap_err().code,
            "invalid_settings"
        );
    }
    assert_eq!(settings::load(data.path()), expected);
}

#[test]
fn legacy_config_migrates_and_save_roundtrips_after_atomic_replacement() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("config.json");
    fs::write(&path, r#"{"idle_secs":42,"extra_editor_processes":[" afterfx.EXE ","Legacy.exe"],"future":{"x":true}}"#).unwrap();
    let mut config = settings::load(data.path());
    assert_eq!(config.idle_secs, 42);
    assert_eq!(config.blacklist_processes.len(), 5);
    assert!(config.blacklist_processes.iter().any(|name| name == "Resolve.exe"));
    assert!(config.blacklist_processes.iter().any(|name| name == "Legacy.exe"));
    assert!(config.extra_editor_processes.is_empty());
    config.idle_secs = 3600;
    config.memory_tier = MemoryTier::TwoGib;
    config.close_to_tray = false;
    assert_eq!(settings::save(data.path(), &config).unwrap(), config);
    assert_eq!(settings::load(data.path()), config);
    assert_eq!(fs::read_dir(data.path()).unwrap().count(), 1);
    assert_eq!(config.extra["future"]["x"], true);
    fs::write(path, r#"{"idle_secs":86400}"#).unwrap();
    assert_eq!(settings::load(data.path()).idle_secs, 3600);
}

#[test]
fn app_updates_guard_but_does_not_accept_sync_or_unknown_field_writes() {
    let data = tempfile::tempdir().unwrap();
    let state = AppState::open(data.path().to_owned(), None).unwrap();
    let mut request = AppSettings {
        memory_tier: MemoryTier::TwoGib,
        ..Default::default()
    };
    request.sync.manual_proxy_port = Some(1234);
    request.extra.insert("injected".into(), true.into());
    let saved = state.update_settings(request).unwrap();
    assert_eq!(saved.sync.manual_proxy_port, None);
    assert!(!saved.extra.contains_key("injected"));
    assert_eq!(state.guard.status().effective_limit_mb, Some(2048));
    assert_eq!(settings::load(data.path()), saved);
}
