// 职责：验证 AI 界面关键纯规则，不访问网络、库或凭据。
// 输入：合成错误、脱敏标签和模拟作用域。
// 输出：Node 测试回执，覆盖凭据保护、词条采纳和旧作用域隔离。
import assert from "node:assert/strict";
import test from "node:test";
import { AI_DEFAULT_BATCH_INTERVAL_MS, aiBatchIntervalFromSeconds } from "../src/ai/batchThrottle.mjs";
import { aiErrorText, isAiScopeCurrent, maskedKeyLabel, suggestionChips, summarizeAiQueue } from "../src/ai/uiRules.mjs";

const syntheticSecret = "synthetic-key-value-DEMO";

test("AI errors only show allowlisted messages or a fixed fallback", () => {
  assert.match(aiErrorText({ code: "ai_http_auth", message: syntheticSecret }), /身份验证/);
  assert.equal(aiErrorText({ code: syntheticSecret, message: syntheticSecret }, "固定提示"), "固定提示");
  assert.equal(aiErrorText({ code: "constructor" }, "固定提示"), "固定提示");
  assert.equal(aiErrorText(syntheticSecret, "固定提示"), "固定提示");
});

test("rate-limit hints identify 429, frequency, daily quota and a 4.2 second starting interval", () => {
  for (const code of ["ai_rate_limited", "ai_http_rate_limited"]) {
    const message = aiErrorText({ code, message: syntheticSecret });
    for (const expected of ["HTTP 429", "频率", "每日配额", "4.2 秒"]) assert.ok(message.includes(expected));
    assert.ok(!message.includes(syntheticSecret));
  }
});

test("batch throttle accepts seconds from 1 to 30 and converts 4.2 to the default ms", () => {
  assert.equal(aiBatchIntervalFromSeconds("4.2"), AI_DEFAULT_BATCH_INTERVAL_MS);
  assert.equal(aiBatchIntervalFromSeconds("1"), 1000);
  assert.equal(aiBatchIntervalFromSeconds("30"), 30000);
  for (const text of ["", "0", "0.999", "30.001", "Infinity", "3s"]) {
    assert.ok(Number.isNaN(aiBatchIntervalFromSeconds(text)));
  }
});

test("key label permits only the masked suffix shape", () => {
  assert.equal(maskedKeyLabel("****DEMO"), "****DEMO");
  assert.equal(maskedKeyLabel(syntheticSecret), "****");
  assert.equal(maskedKeyLabel(`****${syntheticSecret}`), "****");
  assert.equal(maskedKeyLabel(null), "****");
});

test("mood and keyword chips are literal, deduplicated, and omit blank values", () => {
  assert.deepEqual(suggestionChips([" 平静 ", "", "平静", "城市/夜景", "  ", "自然"]), ["平静", "城市/夜景", "自然"]);
});

test("asset replies require both unchanged epoch and unchanged asset", () => {
  assert.equal(isAiScopeCurrent(1, 1, "same", "same"), true);
  assert.equal(isAiScopeCurrent(1, 2, "same", "same"), false);
  assert.equal(isAiScopeCurrent(1, 1, "old", "new"), false);
});

test("queue summary distinguishes editor pause, rate limit, progress and no batch", () => {
  assert.deepEqual(summarizeAiQueue(null), { phase: "idle", label: "待命", progress: null, resumable: false });
  const running = { phase: "running", completed: 2, total: 5 };
  assert.equal(summarizeAiQueue(running).progress, "2/5");
  assert.deepEqual(summarizeAiQueue({ ...running, phase: "editor_pause" }), {
    phase: "editor_pause", label: "剪辑避让", progress: "2/5", resumable: false,
  });
  assert.deepEqual(summarizeAiQueue({ ...running, phase: "rate_limited" }), {
    phase: "rate_limited", label: "限流等待", progress: "2/5", resumable: true,
  });
});
