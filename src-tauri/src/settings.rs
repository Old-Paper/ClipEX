// 职责：读取兼容设置、校验阶段 3A 字段并原子保存。
// 输入：本地数据目录中的 config.json 或已授权窗口提交的 AppSettings。
// 输出：归一化设置；写入失败保留原配置，读取失败回退默认。
use std::{collections::HashSet, fs, io::Write, path::Path};

use crate::models::{AppSettings, IpcError};

pub const IDLE_RANGE: std::ops::RangeInclusive<u64> = 30..=3600;
const FILE_NAME: &str = "config.json";

fn process_name(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with('.')
        && !name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
}

fn invalid(message: &str) -> IpcError {
    IpcError::new("invalid_settings", message)
}

pub fn validate(settings: &mut AppSettings) -> Result<(), IpcError> {
    if !IDLE_RANGE.contains(&settings.idle_secs) {
        return Err(invalid("闲时等待必须在 30 至 3600 秒之间。"));
    }
    let mut seen = HashSet::new();
    for name in &mut settings.blacklist_processes {
        *name = name.trim().to_owned();
        if !process_name(name) {
            return Err(invalid("避让进程须为非空文件名，不得填写路径。"));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(invalid("避让进程列表含重复名称（不区分大小写）。"));
        }
    }
    Ok(())
}

fn read(data_dir: &Path) -> Result<(AppSettings, bool), Box<dyn std::error::Error>> {
    let bytes = match fs::read(data_dir.join(FILE_NAME)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok((AppSettings::default(), false));
        }
        Err(err) => return Err(err.into()),
    };
    let mut settings: AppSettings = serde_json::from_slice(&bytes)?;
    let raw: serde_json::Value = serde_json::from_slice(&bytes)?;
    let has_onboarding_marker = raw.get("onboarding_completed").is_some();
    settings.idle_secs = settings
        .idle_secs
        .clamp(*IDLE_RANGE.start(), *IDLE_RANGE.end());
    let mut seen = HashSet::new();
    settings.blacklist_processes = std::mem::take(&mut settings.blacklist_processes)
        .into_iter()
        .chain(std::mem::take(&mut settings.extra_editor_processes))
        .map(|name| name.trim().to_owned())
        .filter(|name| process_name(name) && seen.insert(name.to_lowercase()))
        .collect();
    crate::sync::config::normalize_loaded(&mut settings.sync);
    settings
        .extra
        .retain(|key, _| !crate::sync::config::sensitive_key(key));
    Ok((settings, has_onboarding_marker))
}

pub fn load(data_dir: &Path) -> AppSettings {
    read(data_dir)
        .map(|(settings, _)| settings)
        .unwrap_or_else(|_| {
            eprintln!("warning: ClipEX config.json ignored");
            AppSettings::default()
        })
}

pub(crate) fn load_at_startup(data_dir: &Path, db: &crate::db::AppDb) -> AppSettings {
    let has_roots = || db.list_roots().is_ok_and(|roots| !roots.is_empty());
    match read(data_dir) {
        Ok((settings, true)) => settings,
        Ok((mut settings, false)) => {
            // An explicit false distinguishes an interrupted new onboarding from a legacy library.
            settings.onboarding_completed = has_roots();
            save(data_dir, &settings).unwrap_or(settings)
        }
        Err(_) => {
            // Do not overwrite an unreadable config during startup.
            eprintln!("warning: ClipEX config.json ignored");
            AppSettings {
                onboarding_completed: has_roots(),
                ..AppSettings::default()
            }
        }
    }
}

pub fn save(data_dir: &Path, settings: &AppSettings) -> Result<AppSettings, IpcError> {
    let mut validated = settings.clone();
    validate(&mut validated)?;
    let bytes = serde_json::to_vec_pretty(&validated).map_err(write_error)?;
    let mut temp = tempfile::NamedTempFile::new_in(data_dir).map_err(write_error)?;
    temp.write_all(&bytes).map_err(write_error)?;
    temp.as_file().sync_all().map_err(write_error)?;
    temp.persist(data_dir.join(FILE_NAME))
        .map_err(write_error)?;
    Ok(validated)
}

fn write_error(err: impl std::fmt::Display) -> IpcError {
    eprintln!("warning: ClipEX config.json save failed: {err}");
    IpcError::new("settings_write_failed", "无法写入设置，原设置未更改。")
}
