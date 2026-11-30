// 职责：提供可独立验证的 AI 界面凭据、错误和标签规则。
// 输入：已脱敏配置字段与模型建议文本。
// 输出：安全显示的提示以及显式标签采纳候选。
const rateLimited = "AI 服务暂时不可用或返回 HTTP 429（频率或每日配额受限）。请稍后再试，并检查服务配额；批量识别可先设为 4.2 秒或增大间隔。";

const messages = {
  ai_disabled: "请先在设置中开启 AI 洞察。",
  ai_key_required: "请先在设置中保存 API 密钥。",
  ai_busy: "AI 队列正在处理，请稍后再试。",
  ai_offline: "本地端点不可用或网络中断；仍可使用素材库。",
  ai_audio_disabled: "当前服务未启用音频分析。",
  ai_unsupported: "此素材暂不支持 AI 分析。",
  ai_rate_limited: rateLimited,
  ai_source_changed: "素材已变化，请重新识别。",
  ai_invalid_config: "配置无效，请检查端点、模型 ID 和 API 密钥。",
  ai_auth: "服务拒绝身份验证，请检查 API 密钥。",
  ai_guard_paused: "检测到剪辑软件正在运行，AI 已避让。",
  ai_media_missing: "未找到可用的缩略图或音频片段。",
  ai_provider_error: "AI 服务未能完成请求，请检查配置后重试。",
  ai_timeout: "AI 请求超时，请重试。",
  ai_endpoint_invalid: "端点无效。本机服务请使用带明确端口的 localhost 或 127.0.0.1；云端预设使用 HTTPS。",
  ai_model_invalid: "模型 ID 无效，请检查设置。",
  ai_preset_required: "请在设置中选择 AI 服务预设。",
  ai_key_invalid: "API 密钥格式无效。",
  ai_key_in_config: "请仅在 API Key 字段输入密钥。",
  ai_batch_interval_invalid: "批量识别间隔须在 0 到 60000 毫秒之间。",
  ai_config_write: "无法写入本地 AI 设置。",
  ai_key_store: "无法读取或保存 Windows 凭据。",
  ai_payload_unsupported: "此素材暂不支持 AI 分析。",
  ai_payload_failed: "无法准备缩略图或音频片段。",
  ai_http_auth: "服务拒绝身份验证，请检查 API 密钥。",
  ai_http_rate_limited: rateLimited,
  ai_http_failed: "无法连接 AI 服务或服务请求失败。",
  ai_response_invalid: "AI 服务返回的结果无法识别。",
};

export function aiErrorText(error, fallback = "AI 操作未能完成，请重试。") {
  const code = typeof error === "string" ? error
    : error && typeof error === "object" ? error.code : undefined;
  return typeof code === "string" && Object.hasOwn(messages, code) ? messages[code] : fallback;
}

export function maskedKeyLabel(tail) {
  return typeof tail === "string" && /^\*{4}[\p{L}\p{N}_-]{0,4}$/u.test(tail) ? tail : "****";
}

export function suggestionChips(values) {
  return [...new Set(values.map((value) => value.trim()).filter(Boolean))];
}

export function isAiScopeCurrent(captured, current, capturedId, currentId) {
  return captured === current && capturedId === currentId;
}

export function summarizeAiQueue(queue) {
  const phase = queue?.phase ?? "idle";
  const labels = {
    idle: "待命", running: "运行中", paused: "已暂停", editor_pause: "剪辑避让", rate_limited: "限流等待",
  };
  return {
    phase,
    label: labels[phase],
    progress: queue?.total ? `${queue.completed}/${queue.total}` : null,
    resumable: phase === "paused" || phase === "rate_limited",
  };
}
