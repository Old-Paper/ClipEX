// 职责：定义设置页预设显示、切换默认值和旧凭据隔离判断。
// 输入：用户显式选择的预设与后端返回的脱敏配置。
// 输出：可独立验证的表单字段、官方取 Key 指引及本机端点示例。
import { AI_DEFAULT_BATCH_INTERVAL_MS } from "./batchThrottle.mjs";

export const AI_PRESET_ORDER = ["qwen_omni", "gemini", "deepseek", "custom_or_local"];
export const AI_LOCAL_ENDPOINT_EXAMPLE = "http://127.0.0.1:11434/v1";
export const AI_LOCAL_MODEL_EXAMPLE = "qwen2.5vl:7b";
export const AI_COMPATIBLE_MODEL_EXAMPLE = "gemini-3.5-flash-lite";

export const AI_PRESETS = {
  qwen_omni: {
    label: "阿里云百炼 Qwen-Omni",
    provider_kind: "openai",
    base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    model_id: "qwen3.8-omni-flash",
    audio_enabled: true,
    batch_interval_ms: 0,
    disable_thinking: true,
    guide: "登录阿里云百炼，在 API Key 管理中创建密钥；确认账户与 API 端点的地域一致。",
  },
  gemini: {
    label: "Google Gemini",
    provider_kind: "gemini",
    base_url: "https://generativelanguage.googleapis.com",
    model_id: "gemini-3.1-flash-lite",
    audio_enabled: true,
    batch_interval_ms: AI_DEFAULT_BATCH_INTERVAL_MS,
    disable_thinking: false,
    guide: "登录 Google AI Studio，打开 API Keys，选择项目并创建密钥。",
  },
  deepseek: {
    label: "DeepSeek",
    provider_kind: "openai",
    base_url: "https://api.deepseek.com/v1",
    model_id: "deepseek-flash",
    audio_enabled: false,
    batch_interval_ms: 0,
    disable_thinking: true,
    guide: "登录 DeepSeek 开放平台，在 API Keys 页面创建密钥。",
  },
  custom_or_local: {
    label: "自定义 / 本机",
    provider_kind: "local",
    base_url: "",
    model_id: "",
    audio_enabled: false,
    batch_interval_ms: 0,
    disable_thinking: false,
    guide: "先启动本机的 OpenAI 兼容服务，并加载一个支持视觉输入的模型。",
  },
};

export function aiPresetDefaults(preset) {
  const { provider_kind, base_url, model_id, audio_enabled, disable_thinking, batch_interval_ms } = AI_PRESETS[preset];
  return { preset, provider_kind, base_url, model_id, audio_enabled, disable_thinking, batch_interval_ms };
}

export function aiConfigIdentityChanged(saved, draft) {
  const base = (value) => value.trim().replace(/\/+$/, "");
  return saved.preset !== draft.preset || saved.provider_kind !== draft.provider_kind ||
    base(saved.base_url) !== base(draft.base_url);
}
