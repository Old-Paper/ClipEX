// 职责：定义 AI 设置、洞察、队列的单一 Rust IPC 契约。
// 输入：显式设置请求、经验证的模型输出与本地队列状态。
// 输出：不含原始密钥的视图与 ts-rs 类型绑定。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    #[default]
    Gemini,
    #[serde(rename = "openai")]
    OpenAi,
    Local,
}

impl AiProviderKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::OpenAi => "openai",
            Self::Local => "local",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderPreset {
    QwenOmni,
    Gemini,
    Deepseek,
    CustomOrLocal,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct AiConfig {
    pub enabled: bool,
    pub provider_kind: AiProviderKind,
    pub preset: Option<AiProviderPreset>,
    pub base_url: String,
    pub model_id: String,
    pub audio_enabled: bool,
    pub disable_thinking: bool,
    pub batch_interval_ms: u32,
}

impl AiConfig {
    pub(crate) const MAX_BATCH_INTERVAL_MS: u32 = 60_000;

    pub(crate) fn default_batch_interval_ms(&self) -> u32 {
        match self.provider_kind {
            AiProviderKind::Gemini => 4_200,
            _ => 0,
        }
    }

    pub(crate) fn effective_batch_interval_ms(&self) -> u32 {
        self.batch_interval_ms.min(Self::MAX_BATCH_INTERVAL_MS)
    }
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider_kind: AiProviderKind::Gemini,
            preset: None,
            base_url: "https://generativelanguage.googleapis.com".into(),
            model_id: "gemini-3.1-flash-lite".into(),
            audio_enabled: true,
            disable_thinking: false,
            batch_interval_ms: 4_200,
        }
    }
}

#[derive(Default, Deserialize, TS)]
#[serde(default)]
pub struct AiConfigUpdate {
    pub enabled: bool,
    pub provider_kind: AiProviderKind,
    pub preset: Option<AiProviderPreset>,
    pub base_url: String,
    pub model_id: String,
    pub audio_enabled: bool,
    pub disable_thinking: bool,
    #[ts(optional = nullable)]
    pub batch_interval_ms: Option<u32>,
    pub api_key: Option<String>,
}

#[derive(Serialize, TS)]
pub struct AiConfigView {
    pub enabled: bool,
    pub provider_kind: AiProviderKind,
    pub preset: Option<AiProviderPreset>,
    pub base_url: String,
    pub model_id: String,
    pub audio_enabled: bool,
    pub disable_thinking: bool,
    pub batch_interval_ms: u32,
    pub has_api_key: bool,
    pub api_key_tail: Option<String>,
}

#[derive(Serialize, TS)]
pub struct AiConnectionResult {
    pub latency_ms: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiStatus {
    Ready,
    Failed,
    Unsupported,
}

impl AiStatus {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Failed => "failed",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct AiSuggestion {
    pub asset_category: String,
    pub summary: String,
    pub moods: Vec<String>,
    pub keywords: Vec<String>,
    pub media_traits: String,
}

#[derive(Debug, Serialize, TS)]
pub struct AssetAi {
    pub asset_id: String,
    pub status: AiStatus,
    pub asset_category: String,
    pub summary: String,
    pub moods: Vec<String>,
    pub keywords: Vec<String>,
    pub media_traits: String,
    pub provider_kind: AiProviderKind,
    pub model_id: String,
    pub source_fingerprint: String,
    pub error_code: Option<String>,
    #[ts(type = "number")]
    pub analyzed_at: i64,
    #[ts(type = "number")]
    pub updated_at: i64,
    pub stale: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiQueuePhase {
    #[default]
    Idle,
    Running,
    Paused,
    EditorPause,
    RateLimited,
}

#[derive(Default, Serialize, TS)]
pub struct AiQueueView {
    pub phase: AiQueuePhase,
    pub root_id: Option<String>,
    pub pending: u32,
    pub completed: u32,
    pub total: u32,
    pub active_asset_id: Option<String>,
    pub active_manual: bool,
    pub last_error_code: Option<String>,
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiQueueAction {
    Pause,
    Resume,
    Cancel,
}

pub(super) fn export(dir: &std::path::Path) -> Result<(), ts_rs::ExportError> {
    AiConfigView::export_all_to(dir)?;
    AiConfigUpdate::export_all_to(dir)?;
    AiConnectionResult::export_all_to(dir)?;
    AssetAi::export_all_to(dir)?;
    AiQueueView::export_all_to(dir)?;
    AiQueueAction::export_all_to(dir)?;
    for name in [
        "AiProviderKind",
        "AiProviderPreset",
        "AiConfigUpdate",
        "AiConfigView",
        "AiConnectionResult",
        "AiStatus",
        "AssetAi",
        "AiQueuePhase",
        "AiQueueView",
        "AiQueueAction",
    ] {
        let path = dir.join(format!("{name}.ts"));
        let generated = std::fs::read_to_string(&path)?;
        std::fs::write(path, format!("// 职责：定义本地 AI IPC 数据。\n// 输入：Rust AI 类型契约。\n// 输出：ts-rs 生成的 TypeScript 类型。\n{generated}"))?;
    }
    Ok(())
}
