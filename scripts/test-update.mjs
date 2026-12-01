// 职责：离线验证更新视图的启动调度、提醒过滤和手动反馈规则。
// 输入：生产纯函数、模拟时钟及合成发行结果。
// 输出：node --test scripts/test-update.mjs 的回归断言。
import assert from "node:assert/strict";
import test from "node:test";
import { canAutoCheck, CHECK_FAILED, manualOutcome, scheduleStartupCheck, selectBadge, withLatestCheckTime } from "../src/update/updateState.ts";

const settings = {
  current_version: "0.1.0-alpha.1", auto_check_updates: true, include_prerelease_updates: true,
  ignored_update_version: null, last_update_check_ts: null, checks_available: true,
};
const release = {
  version: "0.1.0-alpha.2", url: "https://example.invalid/releases/v0.1.0-alpha.2",
  summary: "<strong>纯文本</strong>", prerelease: true,
};

test("startup schedules one check for six seconds after mounting and supports cleanup", () => {
  let tick;
  let calls = 0;
  const cancel = scheduleStartupCheck(() => { calls += 1; }, (callback, delay) => {
    assert.equal(delay, 6000);
    tick = callback;
    return 7;
  }, (handle) => {
    assert.equal(handle, 7);
    tick = undefined;
  });
  assert.equal(calls, 0);
  tick();
  assert.equal(calls, 1);
  cancel();
  tick?.();
  assert.equal(calls, 1);
});

test("startup never requests a check in isolation, with unknown settings, or with the preference off", () => {
  assert.equal(canAutoCheck(null), false);
  assert.equal(canAutoCheck({ ...settings, checks_available: false }), false);
  assert.equal(canAutoCheck({ ...settings, auto_check_updates: false }), false);
  assert.equal(canAutoCheck({ ...settings, include_prerelease_updates: false }), true);
  assert.equal(canAutoCheck(settings), true);
});

test("ignoring one exact release hides the badge; clearing restores it and a newer release still surfaces", () => {
  const ignored = { ...settings, ignored_update_version: release.version };
  assert.equal(selectBadge(ignored, release), null);
  assert.equal(selectBadge({ ...ignored, ignored_update_version: null }, release), release);
  const next = { ...release, version: "0.1.0-alpha.3" };
  assert.equal(selectBadge(ignored, next), next);
});

test("the badge respects channel and availability, not the startup preference", () => {
  assert.equal(selectBadge({ ...settings, include_prerelease_updates: false }, release), null);
  assert.equal(selectBadge({ ...settings, checks_available: false }, release), null);
  const stable = { ...release, prerelease: false, version: "0.1.0" };
  assert.equal(selectBadge({ ...settings, include_prerelease_updates: false, auto_check_updates: false }, stable), stable);
});

test("manual feedback can show an ignored release independently of badge filtering", () => {
  const ignored = { ...settings, ignored_update_version: release.version, auto_check_updates: false };
  assert.equal(selectBadge(ignored, release), null);
  assert.deepEqual(manualOutcome({ status: "available", release, settings: ignored, ignored: false }), { kind: "available", release });
  assert.deepEqual(manualOutcome({ status: "up_to_date", settings }), { kind: "up_to_date" });
});

test("manual errors have actionable static fallback", () => {
  assert.deepEqual(manualOutcome({ status: "failed", message: null }), { kind: "error", message: CHECK_FAILED });
  assert.deepEqual(manualOutcome({ status: "failed", message: "请检查网络。" }), { kind: "error", message: "请检查网络。" });
  assert.equal(manualOutcome({ status: "skipped" }).kind, "error");
});

test("a stale check timestamp cannot roll back persisted preferences or the last successful check", () => {
  const saved = { ...settings, auto_check_updates: false, ignored_update_version: release.version };
  const older = { ...settings, last_update_check_ts: 1000 };
  const latest = { ...saved, last_update_check_ts: 1010 };
  assert.deepEqual(withLatestCheckTime(saved, older), { ...saved, last_update_check_ts: 1000 });
  assert.deepEqual(withLatestCheckTime(latest, older), latest);
});
