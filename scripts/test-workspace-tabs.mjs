// 职责：离线验证实际工作区状态模型，包括异步世代隔离。
// 输入：纯 TypeScript 状态函数与模拟本地存储，不调用 Tauri。
// 输出：Node TAP 结果；任意断言失败返回非零状态。
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  ACTIVE_ROOT_KEY, isCurrentScope, nextWorkspaceScope, persistActiveRoot, readActiveRoot, resolveActiveRoot,
} from "../src/lib/workspaceTabs.ts";

const initial = () => ({ activeRootId: null, crossSearch: false, scopeEpoch: 0 });

function memoryStorage() {
  const values = new Map();
  return {
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
    removeItem: (key) => values.delete(key),
  };
}

test("switching library resets cross-search and increments the scope epoch", () => {
  const a = nextWorkspaceScope(initial(), "A");
  const across = nextWorkspaceScope(a, "A", true);
  assert.equal(across.crossSearch, true);
  assert.strictEqual(nextWorkspaceScope(across, "A", true), across);
  const b = nextWorkspaceScope(across, "B", true);
  assert.deepEqual(b, { activeRootId: "B", crossSearch: false, scopeEpoch: 3 });
  assert.strictEqual(nextWorkspaceScope(b, "B"), b);
});

test("detach keeps a still-mounted active library, falls back when needed, handles zero roots", () => {
  assert.equal(resolveActiveRoot(["A", "C"], "C"), "C");
  assert.equal(resolveActiveRoot(["A", "C"], "B"), "A");
  assert.equal(resolveActiveRoot([], "A"), null);
  assert.strictEqual(nextWorkspaceScope(initial(), null, true).crossSearch, false);
});

test("local storage restores the previous active ID and clears it when all roots are detached", () => {
  const store = memoryStorage();
  assert.equal(readActiveRoot(store), null);
  persistActiveRoot(store, "B");
  assert.equal(store.getItem(ACTIVE_ROOT_KEY), "B");
  assert.equal(resolveActiveRoot(["A", "B"], readActiveRoot(store)), "B");
  const fallback = resolveActiveRoot(["A"], readActiveRoot(store));
  persistActiveRoot(store, fallback);
  assert.equal(readActiveRoot(store), "A");
  persistActiveRoot(store, null);
  assert.equal(readActiveRoot(store), null);
});

test("late tree, page, tag, specs and rights responses do not enter a different scope, even after A → B → A", async () => {
  let scope = nextWorkspaceScope(initial(), "A");
  const read = () => scope;
  const received = [];
  const sources = ["tree", "cards", "tags", "specs", "rights"];
  let release;
  const barrier = new Promise((resolve) => { release = resolve; });
  const requests = sources.map(async (source) => {
    const epoch = read().scopeEpoch;
    await barrier;
    if (isCurrentScope(read, epoch)) received.push(source);
  });
  scope = nextWorkspaceScope(scope, "B");
  scope = nextWorkspaceScope(scope, "A");
  release();
  await Promise.all(requests);
  assert.deepEqual(received, []);
  assert.equal(isCurrentScope(read, scope.scopeEpoch), true);
});
