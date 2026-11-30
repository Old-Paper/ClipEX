// 职责：离线验证 AI 设置的预设默认值与旧密钥隔离。
// 输入：四种显式预设和模拟的旧版／已保存设置。
// 输出：无网络访问的 Node 测试回执。
import assert from "node:assert/strict";
import test from "node:test";
import {
  AI_COMPATIBLE_MODEL_EXAMPLE, AI_LOCAL_ENDPOINT_EXAMPLE, AI_LOCAL_MODEL_EXAMPLE, AI_PRESETS, AI_PRESET_ORDER,
  aiConfigIdentityChanged, aiPresetDefaults,
} from "../src/ai/presets.mjs";

for (const [preset, provider_kind, base_url, model_id, audio_enabled, disable_thinking, batch_interval_ms] of [
  ["qwen_omni", "openai", "https://dashscope.aliyuncs.com/compatible-mode/v1", "qwen3.8-omni-flash", true, true, 0],
  ["gemini", "gemini", "https://generativelanguage.googleapis.com", "gemini-3.1-flash-lite", true, false, 4200],
  ["deepseek", "openai", "https://api.deepseek.com/v1", "deepseek-flash", false, true, 0],
]) {
  test(`preset ${preset} prefills only service, model and supported options`, () => {
    assert.deepEqual(aiPresetDefaults(preset), {
      preset, provider_kind, base_url, model_id, audio_enabled, disable_thinking, batch_interval_ms,
    });
  });
}

test("tutorial maps each preset to the matching console or local setup", () => {
  const consoleLabels = {
    qwen_omni: /阿里云百炼.*API Key/,
    gemini: /Google AI Studio.*API Keys/,
    deepseek: /DeepSeek 开放平台.*API Keys/,
    custom_or_local: /本机.*OpenAI 兼容.*视觉/,
  };
  for (const preset of AI_PRESET_ORDER) assert.match(AI_PRESETS[preset].guide, consoleLabels[preset]);
  assert.equal(AI_LOCAL_ENDPOINT_EXAMPLE, "http://127.0.0.1:11434/v1");
  assert.equal(AI_LOCAL_MODEL_EXAMPLE, "qwen2.5vl:7b");
  assert.equal(AI_COMPATIBLE_MODEL_EXAMPLE, "gemini-3.5-flash-lite");
});

test("custom/local does not auto-fill an endpoint or model or turn on optional sending", () => {
  assert.deepEqual(AI_PRESET_ORDER, ["qwen_omni", "gemini", "deepseek", "custom_or_local"]);
  assert.deepEqual(aiPresetDefaults("custom_or_local"), {
    preset: "custom_or_local", provider_kind: "local", base_url: "", model_id: "",
    audio_enabled: false, disable_thinking: false, batch_interval_ms: 0,
  });
  assert.equal(AI_LOCAL_ENDPOINT_EXAMPLE, "http://127.0.0.1:11434/v1");
});

test("saved key is not reused after protocol, provider preset or endpoint changes", () => {
  const gemini = aiPresetDefaults("gemini");
  const legacy = { ...gemini, preset: null };
  assert.equal(aiConfigIdentityChanged(legacy, { ...legacy, model_id: "legacy-model" }), false);
  assert.equal(aiConfigIdentityChanged(legacy, gemini), true);
  assert.equal(aiConfigIdentityChanged(gemini, { ...gemini, provider_kind: "local" }), true);
  assert.equal(aiConfigIdentityChanged(gemini, { ...gemini, base_url: "https://example.invalid" }), true);
  assert.equal(aiConfigIdentityChanged(gemini, { ...gemini, base_url: ` ${gemini.base_url}/ ` }), false);
});
