// 职责：验证本地与显式 AI 搜索的状态边界。
// 输入：合成按键、草稿、假定时器和延期结果。
// 输出：离线 Node 断言，不启动应用或调用网络。
import assert from "node:assert/strict";
import { test } from "node:test";
import { isSearchTicketCurrent, scheduleLocalSearch, searchKey, searchMode, showAiHandoff } from "../src/lib/searchMode.ts";

test("Enter is local, Ctrl+Enter is explicit AI, IME Enter is neither", () => {
  const key = { key: "Enter", ctrlKey: false, isComposing: false };
  assert.equal(searchKey(key), "local");
  assert.equal(searchKey({ ...key, ctrlKey: true }), "ai");
  assert.equal(searchKey({ ...key, ctrlKey: true, isComposing: true }), null);
});

test("only the latest draft is run after 150ms", () => {
  const pending = new Map();
  let nextId = 0;
  const schedule = (fn, delay) => {
    assert.equal(delay, 150);
    pending.set(++nextId, fn);
    return nextId;
  };
  const cancel = (id) => pending.delete(id);
  const calls = [];
  scheduleLocalSearch(() => calls.push("a"), schedule, cancel)();
  scheduleLocalSearch(() => calls.push("ab"), schedule, cancel);
  assert.deepEqual(calls, []);
  for (const run of pending.values()) run();
  assert.deepEqual(calls, ["ab"]);
});

test("editing exits AI and old responses cannot win after typing the same text or switching libraries", async () => {
  const initial = { revision: 1, scopeEpoch: 1 };
  let current = initial;
  const delayedIsCurrent = Promise.resolve().then(() => isSearchTicketCurrent(initial, current));
  assert.equal(searchMode("pine", isSearchTicketCurrent(initial, current)), "ai");
  current = { ...initial, revision: 3 };
  assert.equal(searchMode("pine", isSearchTicketCurrent(initial, current)), "local");
  assert.equal(await delayedIsCurrent, false);
  assert.equal(isSearchTicketCurrent(initial, { ...initial, scopeEpoch: 2 }), false);
  assert.equal(searchMode("  ", false), "idle");
});

test("zero results hand off only after the current local request has completed", () => {
  assert.equal(showAiHandoff("local", 0, false, null, true, true), true);
  assert.equal(showAiHandoff("local", 0, false, null, false, false), false);
  assert.equal(showAiHandoff("local", 0, false, null, true, false), false);
  assert.equal(showAiHandoff("local", 0, true, null, true, true), false);
  assert.equal(showAiHandoff("local", 0, false, "error", true, true), false);
  assert.equal(showAiHandoff("local", 1, false, null, true, true), false);
  assert.equal(showAiHandoff("ai", 0, false, null, true, true), false);
  assert.equal(showAiHandoff("idle", 0, false, null, true, true), false);
});
