// 职责：离线验证素材网生命周期显示与原生视口重送规则。
// 输入：合成 Rust 标签快照、视口矩形及模拟布局确认。
// 输出：Node 测试结果，不读取资料库、不发起网络或 IPC。
import assert from "node:assert/strict";
import test from "node:test";
import { createLayoutBarrier } from "../src/portal/layoutBarrier.ts";
import { handoffViewport, needsTabActivation, RESET_VIEWPORT } from "../src/portal/viewportHandoff.ts";
import { EMPTY_VIEWPORT, hasArea, newerSnapshot, nextLayoutSeq, viewportBounds, viewportState } from "../src/portal/viewportRules.ts";

const ready = { status: "ready", active_tab_id: "tab-1", diagnostic: null, guard_process: null };
const bounds = { x: 9, y: 32, width: 480, height: 320 };

test("activation commands never imply ready; require current tab state", () => {
  assert.equal(viewportState(ready, "tab-1", true).status, "booting");
  assert.equal(viewportState(ready, "tab-2", false).status, "booting");
  assert.equal(viewportState({ ...ready, status: "booting" }, "tab-1", false).status, "booting");
  assert.equal(viewportState(ready, "tab-1", false).status, "ready");
});

test("reselecting the current ready tab must not issue a zero-viewport activation", () => {
  assert.equal(needsTabActivation(ready, "tab-1"), false);
  assert.equal(needsTabActivation(ready, "tab-2"), true);
  assert.equal(needsTabActivation({ ...ready, status: "sleeping" }, "tab-1"), true);
});

test("successful handoff invalidates old geometry only after native accepted the reset", async () => {
  let accept;
  const resetting = new Promise((done) => { accept = done; });
  const marks = [];
  const pending = handoffViewport((viewport) => {
    assert.deepEqual(viewport, EMPTY_VIEWPORT);
    return resetting;
  }).then((mark) => marks.push(mark));
  await Promise.resolve();
  assert.deepEqual(marks, []);
  accept();
  await pending;
  assert.deepEqual(marks, [RESET_VIEWPORT]);
  await assert.rejects(handoffViewport(async () => { throw new Error("stale tab"); }), /stale tab/);
});

test("Rust error and editing guard diagnostics remain distinct", () => {
  const diagnostic = { stage: "navigation", code: "synthetic_navigation", message: "模拟导航失败" };
  assert.deepEqual(viewportState({ ...ready, status: "error", diagnostic }, "tab-1", false), {
    status: "error", diagnostic, guardProcess: null,
  });
  const guard = { stage: "guard", code: "guard_paused", message: "模拟剪辑避让" };
  assert.deepEqual(viewportState({ ...ready, status: "guard_paused", diagnostic: guard,
    guard_process: "MockNLE.exe" }, "tab-1", true), {
    status: "guard_paused", diagnostic: guard, guardProcess: "MockNLE.exe",
  });
});

test("workspace revisions are scoped to the opaque epoch and handle u32 rollover", () => {
  const snapshot = { workspace_epoch: "epoch-a", revision: 8 };
  assert.equal(newerSnapshot(snapshot, { ...snapshot, revision: 7 }), false);
  assert.equal(newerSnapshot(snapshot, snapshot), true);
  assert.equal(newerSnapshot(snapshot, { workspace_epoch: "epoch-b", revision: 0 }), true);
  assert.equal(newerSnapshot(snapshot, { workspace_epoch: "", revision: 9 }), false);
  assert.equal(newerSnapshot({ ...snapshot, revision: 0xffffffff }, { ...snapshot, revision: 0 }), true);
  assert.equal(newerSnapshot({ ...snapshot, revision: 0 }, { ...snapshot, revision: 0xffffffff }), false);
});

test("CSS geometry is finite, clipped and restored precisely after collapse", () => {
  assert.equal(hasArea(bounds), true);
  assert.deepEqual(viewportBounds(bounds, false), bounds);
  assert.deepEqual(viewportBounds(bounds, true), EMPTY_VIEWPORT);
  assert.deepEqual(viewportBounds({ ...bounds, height: 0 }, false), EMPTY_VIEWPORT);
  assert.deepEqual(viewportBounds({ ...bounds, y: Number.NaN }, false), EMPTY_VIEWPORT);
  assert.deepEqual(viewportBounds({ ...bounds, width: 32769 }, false), EMPTY_VIEWPORT);
  assert.deepEqual(viewportBounds({ ...bounds, x: -20 }, false), { ...bounds, x: 0, width: 460 });
  assert.deepEqual(viewportBounds(bounds, false), bounds);
});

test("resize retries and effect re-creation cannot reuse an acknowledgement", () => {
  const barrier = createLayoutBarrier();
  const request = { epoch: "a", tabId: "tab-1", layoutSeq: nextLayoutSeq(), key: "viewport", hidden: false };
  barrier.begin(request);
  assert.equal(barrier.ready("a", "tab-1", "viewport"), false);
  barrier.invalidate();
  const retry = { ...request, layoutSeq: nextLayoutSeq() };
  barrier.begin(retry);
  assert.ok(retry.layoutSeq > request.layoutSeq);
  assert.equal(barrier.acknowledge(request, { tab_id: "tab-1", layout_seq: request.layoutSeq, visible: true }), false);
  assert.equal(barrier.acknowledge(retry, { tab_id: "tab-1", layout_seq: retry.layoutSeq, visible: true }), true);
  assert.equal(barrier.ready("a", "tab-1", "viewport"), true);
});
