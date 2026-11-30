// 职责：离线验证素材网生命周期显示与原生视口重送规则。
// 输入：合成 Rust 快照、命令代数及模拟布局确认。
// 输出：Node 测试结果，不读取资料库、不发起网络或 IPC。
import assert from "node:assert/strict";
import test from "node:test";
import { createResizeGate, hasArea, viewportState } from "../src/portal/viewportRules.ts";

const pending = { kind: "pending" };
const observing = { kind: "observing", floor: 7, failure: null };
const ready = { status: "ready", active_site_id: "synthetic", diagnostic: null, guard_process: null };
const bounds = { x: 9, y: 32, width: 480, height: 320 };
const startFailure = { stage: "activate", code: "synthetic_code", message: "模拟启动失败" };

test("invoking activation never implies ready: require fresh state for the current site", () => {
  assert.equal(viewportState(ready, 8, "synthetic", pending).status, "booting");
  assert.equal(viewportState(ready, 7, "synthetic", observing).status, "booting");
  assert.equal(viewportState(ready, 8, "other_site", observing).status, "booting");
  assert.equal(viewportState({ ...ready, status: "booting" }, 8, "synthetic", observing).status, "booting");
  assert.equal(viewportState(ready, 8, "synthetic", observing).status, "ready");
});

test("fresh backend errors and Guard diagnostics beat generic invoke failures", () => {
  const failedAttempt = { ...observing, failure: startFailure };
  assert.deepEqual(viewportState(ready, 8, "synthetic", failedAttempt), {
    status: "error", diagnostic: startFailure, guardProcess: null,
  });
  const diagnostic = { stage: "navigation", code: "synthetic_navigation", message: "模拟导航失败" };
  assert.deepEqual(viewportState({ ...ready, status: "error", diagnostic }, 8, "synthetic", failedAttempt), {
    status: "error", diagnostic, guardProcess: null,
  });
  const guard = { stage: "guard", code: "guard_paused", message: "模拟剪辑避让" };
  assert.deepEqual(viewportState({ ...ready, status: "guard_paused", diagnostic: guard, guard_process: "MockNLE.exe" }, 8,
    "synthetic", failedAttempt), { status: "guard_paused", diagnostic: guard, guardProcess: "MockNLE.exe" });
});

test("a failed state read is replaced by a valid later snapshot without reactivating", () => {
  const failure = { stage: "state", code: "portal_state_failed", message: "模拟状态读取失败" };
  const attempt = { ...observing, failure };
  assert.equal(viewportState(ready, 7, "synthetic", attempt).status, "error");
  assert.equal(viewportState(ready, 8, "synthetic", attempt).status, "ready");
});

test("explicit retry starts in booting and ignores pre-retry errors and stale sleep", () => {
  const error = { ...ready, status: "error", diagnostic: startFailure };
  assert.equal(viewportState(error, 10, "synthetic", pending).status, "booting");
  assert.equal(viewportState(error, 10, "synthetic", { ...observing, floor: 10 }).status, "booting");
  const sleeping = { ...ready, status: "sleeping", active_site_id: null };
  assert.equal(viewportState(sleeping, 7, "synthetic", observing).status, "booting");
  assert.equal(viewportState(sleeping, 8, "synthetic", observing).status, "sleeping");
});

test("booting resize does not dedupe; first ready resize must run at the same bounds", () => {
  const gate = createResizeGate();
  gate.begin("booting", bounds, 1)();
  gate.begin("booting", bounds, 1)();
  gate.begin("ready", bounds, 1)();
  assert.equal(gate.begin("ready", bounds, 1), null);
  assert.equal(gate.begin("error", bounds, 1), null);
  assert.equal(gate.begin("sleeping", bounds, 1), null);
  assert.equal(gate.begin("guard_paused", bounds, 1), null);
});

test("failed or invalidated resize is not cached; DPI changes force a fresh sync", () => {
  const gate = createResizeGate();
  gate.begin("ready", bounds, 1)();
  assert.equal(typeof gate.begin("ready", bounds, 2), "function");
  // A rejected native command never calls its confirmation.
  const staleConfirmation = gate.begin("ready", bounds, 2);
  assert.equal(typeof staleConfirmation, "function");
  gate.reset();
  staleConfirmation();
  gate.begin("ready", bounds, 2)();
  assert.equal(gate.begin("ready", bounds, 2), null);
});

test("a 0x0 rectangle defers activation but syncs collapse and exact restoration", () => {
  const gate = createResizeGate();
  const collapsed = { ...bounds, width: 0, height: 0 };
  assert.equal(hasArea(collapsed), false);
  assert.equal(hasArea({ ...bounds, height: 0 }), false);
  assert.equal(hasArea(bounds), true);
  gate.begin("ready", bounds, 1)();
  gate.begin("ready", collapsed, 1)();
  assert.equal(gate.begin("ready", collapsed, 1), null);
  gate.begin("ready", bounds, 1)();
  assert.equal(gate.begin("ready", bounds, 1), null);
});
