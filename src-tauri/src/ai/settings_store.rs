// 职责：管理本地 AI 配置和独立 DPAPI 凭据的替换、读取与脱敏。
// 输入：私有数据目录、用户设置请求与可选明文密钥。
// 输出：安全视图与仅用于当前请求的受限连接参数。
use std::{fs, io::Write, path::Path};

use zeroize::Zeroizing;

use super::{config, presets, secret, transport::Failure};
use crate::models::{AiConfig, AiConfigUpdate, AiConfigView, AiProviderKind};

const CONFIG: &str = "ai-config.json";

pub(super) fn load(dir: &Path) -> AiConfig {
    let path = dir.join(CONFIG);
    let result = (|| {
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > 16 * 1024 || crate::media::paths::is_reparse_point(&meta)
        {
            return None;
        }
        let json: serde_json::Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let needs_default = json.get("batch_interval_ms").is_none();
        let mut settings: AiConfig = serde_json::from_value(json).ok()?;
        presets::normalize(&mut settings);
        settings.batch_interval_ms = if needs_default {
            settings.default_batch_interval_ms()
        } else {
            settings.effective_batch_interval_ms()
        };
        Some(settings)
    })();
    result.unwrap_or_else(|| {
        let mut settings = AiConfig {
            preset: Some(crate::models::AiProviderPreset::QwenOmni),
            disable_thinking: true,
            ..AiConfig::default()
        };
        presets::normalize(&mut settings);
        settings.batch_interval_ms = settings.default_batch_interval_ms();
        settings
    })
}

pub(super) fn view(dir: &Path, config: &AiConfig) -> Result<AiConfigView, Failure> {
    let key = secret::load(dir)?;
    Ok(AiConfigView {
        enabled: config.enabled,
        provider_kind: config.provider_kind,
        preset: config.preset,
        base_url: config.base_url.clone(),
        model_id: config.model_id.clone(),
        audio_enabled: config.audio_enabled,
        disable_thinking: config.disable_thinking,
        batch_interval_ms: config.effective_batch_interval_ms(),
        has_api_key: key.is_some(),
        api_key_tail: key.as_ref().map(|key| {
            if key.len() <= 4 {
                "****".into()
            } else {
                format!("****{}", &key[key.len() - 4..])
            }
        }),
    })
}

pub(super) fn endpoint(settings: &AiConfig, local_only: bool) -> Result<config::Endpoint, Failure> {
    if local_only
        && (settings.provider_kind != AiProviderKind::Local
            || !settings.base_url.starts_with("http://"))
    {
        return Err(Failure::new(
            "ai_offline_only",
            "隔离验证仅允许本地回环模型。",
        ));
    }
    config::validate_connection(
        settings.provider_kind,
        &settings.base_url,
        &settings.model_id,
        settings.preset,
        settings.disable_thinking,
    )
}

pub(super) fn connection(
    dir: &Path,
    settings: &AiConfig,
    local_only: bool,
) -> Result<(config::Endpoint, Option<Zeroizing<String>>), Failure> {
    if !settings.enabled {
        return Err(Failure::new(
            "ai_disabled",
            "请先在设置中启用 AI 识图听音。",
        ));
    }
    let endpoint = endpoint(settings, local_only)?;
    let key = secret::load(dir)?;
    if key.is_none() && settings.provider_kind != AiProviderKind::Local {
        return Err(Failure::new(
            "ai_key_required",
            "请先保存该服务商的 API Key。",
        ));
    }
    Ok((endpoint, key))
}

pub(super) fn save(
    dir: &Path,
    previous: &AiConfig,
    update: AiConfigUpdate,
    local_only: bool,
) -> Result<AiConfig, Failure> {
    let key = update.api_key.map(Zeroizing::new);
    let key = key.filter(|val| !val.is_empty());
    if let Some(key) = &key {
        secret::validate_key(key)?;
    }
    if previous.preset.is_some() && update.preset.is_none() && dir.join(CONFIG).exists() {
        return Err(Failure::new("ai_preset_required", "请选择 AI 服务预设。"));
    }
    if update
        .batch_interval_ms
        .is_some_and(|ms| ms > AiConfig::MAX_BATCH_INTERVAL_MS)
    {
        return Err(Failure::new(
            "ai_batch_interval_invalid",
            "批量识别间隔须在 0 到 60000 毫秒之间。",
        ));
    }
    let mut next = AiConfig {
        enabled: update.enabled,
        provider_kind: update.provider_kind,
        preset: update.preset,
        base_url: update.base_url.trim().trim_end_matches('/').to_owned(),
        model_id: update.model_id.trim().to_owned(),
        audio_enabled: update.audio_enabled,
        disable_thinking: update.disable_thinking,
        batch_interval_ms: 0,
    };
    presets::normalize(&mut next);
    next.batch_interval_ms = update.batch_interval_ms.unwrap_or_else(|| {
        if next.provider_kind == previous.provider_kind && next.preset == previous.preset {
            previous.effective_batch_interval_ms()
        } else {
            next.default_batch_interval_ms()
        }
    });
    endpoint(&next, local_only)?;
    let old_key = secret::load(dir)?;
    for key in [key.as_ref(), old_key.as_ref()].into_iter().flatten() {
        if next.base_url.contains(key.as_str()) || next.model_id.contains(key.as_str()) {
            return Err(Failure::new(
                "ai_key_in_config",
                "请仅在 API Key 字段输入密钥。",
            ));
        }
    }
    let switched = previous.provider_kind != next.provider_kind
        || previous.base_url != next.base_url
        || previous.preset != next.preset;
    if switched {
        // Clear before switching endpoints; a failed file replacement cannot send an old key elsewhere.
        secret::clear(dir)?;
    }
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| write_failure())?;
    serde_json::to_writer_pretty(file.as_file_mut(), &next).map_err(|_| write_failure())?;
    file.flush().map_err(|_| write_failure())?;
    file.as_file().sync_all().map_err(|_| write_failure())?;
    // Never leave a newly installed key attached to previous endpoint metadata on failure.
    file.persist(dir.join(CONFIG))
        .map_err(|_| write_failure())?;
    if let Some(key) = key {
        // On failure the caller must reload the now-committed configuration from disk.
        secret::save(dir, key)?;
    }
    Ok(next)
}

fn write_failure() -> Failure {
    Failure::new("ai_config_write", "无法写入本地 AI 设置。")
}

#[cfg(test)]
#[path = "settings_store_tests.rs"]
mod tests;
