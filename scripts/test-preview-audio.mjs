// 职责：用 Node 内置测试器验证前端试听状态与响度运算。
// 输入：生产代码中的偏好 reducer、持久化 store 以及响度函数。
// 输出：`node --test scripts/test-preview-audio.mjs` 的回归结果（Node 24，无新增依赖）。
import assert from "node:assert/strict";
import test from "node:test";
import { gainForLoudness, isCorsPreviewSource, nativePreviewVolume } from "../src/preview/loudness.ts";
import { readPreviewAudioPrefs, reducePreviewAudio } from "../src/preview/volumeStore.ts";

const changeBy = (prefs, direction) => reducePreviewAudio(prefs, { type: "adjust", direction });
const toggle = (prefs) => reducePreviewAudio(prefs, { type: "toggleMute" });
const closeTo = (actual, expected) => assert.ok(Math.abs(actual - expected) < 1e-10, `${actual} != ${expected}`);

test("first run is audible at 50%, with normalization off; invalid storage recovers", () => {
  const expected = { percent: 50, lastNonzero: 50, muted: false, normalize: false };
  for (const json of [null, "undefined", "{}", "[]", "null", '{"percent":"75","normalize":"true"}']) {
    assert.deepEqual(readPreviewAudioPrefs(json), expected);
  }
  assert.deepEqual(readPreviewAudioPrefs('{"percent":102,"lastNonzero":25,"muted":false,"normalize":true}'),
    { percent: 100, lastNonzero: 100, muted: false, normalize: true });
  assert.equal(readPreviewAudioPrefs('{"percent":47}').percent, 45);
});

test("wheel changes are exact 5% integer steps, clamped at both ends", () => {
  let prefs = readPreviewAudioPrefs(null);
  for (let percent = 55; percent <= 105; percent += 5) {
    prefs = changeBy(prefs, 1);
    assert.equal(prefs.percent, Math.min(percent, 100));
  }
  for (let percent = 95; percent >= 0; percent -= 5) {
    prefs = changeBy(prefs, -1);
    assert.equal(prefs.percent, percent);
    assert.equal(prefs.muted, percent === 0);
  }
  assert.strictEqual(changeBy(prefs, -1), prefs);
});

test("click-mute remembers the prior nonzero percentage; scrolling up unmutes at 5%", () => {
  const prefs = changeBy(readPreviewAudioPrefs(null), 1);
  const muted = toggle(prefs);
  assert.deepEqual(muted, { ...prefs, muted: true });
  assert.deepEqual(toggle(readPreviewAudioPrefs(JSON.stringify(muted))), prefs);
  assert.strictEqual(changeBy(muted, -1), muted);
  const wheelUnmuted = changeBy(muted, 1);
  assert.deepEqual(wheelUnmuted, { ...prefs, percent: 5, lastNonzero: 5 });
});

test("wheel-to-zero persists; click restores the previous 5%, while wheel returns at 5%", () => {
  const zero = changeBy(readPreviewAudioPrefs('{"percent":5,"normalize":true}'), -1);
  const restored = readPreviewAudioPrefs(JSON.stringify(zero));
  assert.deepEqual(restored, { percent: 0, lastNonzero: 5, muted: true, normalize: true });
  assert.deepEqual(toggle(restored), { percent: 5, lastNonzero: 5, muted: false, normalize: true });
  assert.deepEqual(changeBy(restored, 1), { percent: 5, lastNonzero: 5, muted: false, normalize: true });
});

test("one active preference store writes synchronously and notifies all subscribers", async (t) => {
  const records = new Map([["clipex.preview-audio", '{"percent":85,"muted":true}']]);
  const original = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: {
    getItem: (key) => records.get(key) ?? null,
    setItem: (key, value) => records.set(key, value),
  } });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "localStorage", original);
    else delete globalThis.localStorage;
  });
  const { getPreviewAudio, subscribePreviewAudio, updatePreviewAudio, PREVIEW_AUDIO_KEY } =
    await import("../src/preview/volumeStore.ts?storage-test");
  assert.deepEqual(getPreviewAudio(), { percent: 85, lastNonzero: 85, muted: true, normalize: false });
  const seen = [];
  const unsubscribe = subscribePreviewAudio(() => seen.push(JSON.parse(records.get(PREVIEW_AUDIO_KEY))));
  const detach = subscribePreviewAudio(() => seen.push(getPreviewAudio()));
  updatePreviewAudio({ type: "normalize", enabled: true });
  const normalized = { ...getPreviewAudio(), normalize: true };
  assert.deepEqual(seen, [normalized, normalized]);
  updatePreviewAudio({ type: "normalize", enabled: true });
  unsubscribe();
  detach();
  updatePreviewAudio({ type: "toggleMute" });
  assert.deepEqual(seen, [normalized, normalized]);
  assert.deepEqual(readPreviewAudioPrefs(records.get(PREVIEW_AUDIO_KEY)), { ...normalized, muted: false });
});

test("normalization targets -18 LUFS, applies attenuation and never boosts above +6 dB", () => {
  for (const invalid of [null, NaN, -Infinity, Infinity]) assert.equal(gainForLoudness(invalid), 1);
  assert.equal(gainForLoudness(-18), 1);
  closeTo(gainForLoudness(-12), 10 ** (-6 / 20));
  closeTo(gainForLoudness(-20), 10 ** (2 / 20));
  closeTo(gainForLoudness(-24), 10 ** (6 / 20));
  closeTo(gainForLoudness(-50), 10 ** (6 / 20));
});

test("native fallback never boosts element.volume; disabling normalization is passthrough", () => {
  assert.equal(nativePreviewVolume(65, true, -24), 0.65);
  assert.equal(nativePreviewVolume(65, false, -6), 0.65);
  assert.equal(nativePreviewVolume(65, true, null), 0.65);
  closeTo(nativePreviewVolume(65, true, -12), 0.65 * 10 ** (-6 / 20));
});

test("only trusted URL shapes enter a CORS probe; pattern matches are not CORS proof", () => {
  for (const src of ["asset://localhost/source", "http://asset.localhost/file", "https://asset.localhost/file",
    "http://127.0.0.1:54321/media?token=test"]) assert.equal(isCorsPreviewSource(src), true, src);
  for (const src of ["file:///source", "http://127.0.0.1:54321/other", "http://localhost:54321/media",
    "http://user@asset.localhost/file", "http://asset.localhost.example.org/media", "/media", "blob:media"]) {
    assert.equal(isCorsPreviewSource(src), false, src);
  }
});
