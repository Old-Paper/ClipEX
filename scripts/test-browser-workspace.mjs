// 职责：离线覆盖浏览器工作区的抽屉/设置交接与本地首选项。
// 输入：模拟 Native ACK、CSS 布局、历史首选项和当前库选择。
// 输出：Node 单元测试结果；不需要 WebView2，不访问实网或正式资料库。
import assert from "node:assert/strict";
import test from "node:test";
import { selectDirectTarget } from "../src/portal/directTarget.ts";
import { createLayoutBarrier } from "../src/portal/layoutBarrier.ts";
import { bookmark, orderSites, readSitesOrder, saveSitesOrder } from "../src/portal/preferences.ts";
import { EMPTY_VIEWPORT, nextLayoutSeq, viewportBounds } from "../src/portal/viewportRules.ts";

const request = (tabId, key, hidden = false, epoch = "epoch-1") => ({
  tabId, key, hidden, epoch, layoutSeq: nextLayoutSeq(),
});
const ack = (layout, visible) => ({ tab_id: layout.tabId, layout_seq: layout.layoutSeq, visible });
const body = { x: 0, y: 85, width: 1200, height: 680 };

test("drawer reserves space before its current resize may reveal it", () => {
  const barrier = createLayoutBarrier();
  const full = request("tab", "full");
  const drawer = request("tab", "sniffer");
  barrier.begin(full);
  assert.equal(barrier.acknowledge(full, ack(full, true)), true);
  barrier.begin(drawer);
  assert.deepEqual(viewportBounds({ ...body, width: 860 }, false), { ...body, width: 860 });
  assert.equal(barrier.ready(drawer.epoch, "tab", "sniffer"), false);
  assert.equal(barrier.acknowledge(drawer, ack(full, true)), false);
  assert.equal(barrier.acknowledge(drawer, ack(drawer, true)), true);
  assert.equal(barrier.ready(drawer.epoch, "tab", "sniffer"), true);
});

test("settings require a matching hidden ACK; tab, epoch and request order all fence visibility", () => {
  const barrier = createLayoutBarrier();
  const earlier = request("tab-1", "settings", true);
  const current = request("tab-2", "settings", true, "epoch-2");
  assert.deepEqual(viewportBounds(body, true), EMPTY_VIEWPORT);
  barrier.begin(earlier);
  barrier.begin(current);
  assert.equal(barrier.acknowledge(earlier, ack(earlier, false)), false);
  assert.equal(barrier.acknowledge(current, ack(current, true)), false);
  assert.equal(barrier.acknowledge(current, { ...ack(current, false), tab_id: "tab-1" }), false);
  assert.equal(barrier.ready("epoch-2", "tab-2", "settings"), false);
  assert.equal(barrier.acknowledge(current, ack(current, false)), true);
  assert.equal(barrier.ready("epoch-2", "tab-2", "settings"), true);
  assert.equal(barrier.ready("epoch-1", "tab-2", "settings"), false);
  assert.equal(barrier.ready("epoch-2", "tab-1", "settings"), false);
  barrier.invalidate();
  assert.equal(barrier.ready("epoch-2", "tab-2", "settings"), false);
});

test("direct destination uses the selected child, then that library's own default, then its root", () => {
  const defaults = { rootA: "sounds/clicks", rootB: "video/ideas" };
  assert.deepEqual(selectDirectTarget("rootA", "images", defaults), { root_id: "rootA", rel_dir: "images" });
  assert.deepEqual(selectDirectTarget("rootB", "", defaults), { root_id: "rootB", rel_dir: "video/ideas" });
  assert.deepEqual(selectDirectTarget("rootC", null, defaults), { root_id: "rootC", rel_dir: "" });
  assert.equal(selectDirectTarget(null, "images", defaults), null);
  assert.deepEqual(selectDirectTarget("toString", "", defaults), { root_id: "toString", rel_dir: "" });
});

test("bookmarks strip private query and fragment; ordering keeps only current trusted site IDs", () => {
  const first = { id: "builtin-a", name: "A", url: "https://example.org/" };
  const second = { id: "custom-b", name: "B", url: "https://example.net/path?session=private#fragment" };
  assert.equal(bookmark(second).url, "https://example.net/path");
  assert.equal(bookmark({ ...second, url: "https://user:pass@example.net/" }), null);
  assert.equal(bookmark({ ...second, url: "http://example.net/" }), null);
  assert.deepEqual(orderSites([first, second], ["unknown", second.id, second.id], []).map(({ id }) => id), [second.id, first.id]);
  assert.deepEqual(orderSites([first, second], [], [first.id]).map(({ id }) => id), [second.id]);
});

test("legacy open-tab IDs migrate into ordering only and the new order takes precedence", () => {
  const contents = new Map([["clipex.portal.open-tabs", JSON.stringify(["builtin-a", null, "builtin-a", "custom-b"])]]);
  const original = Object.getOwnPropertyDescriptor(globalThis, "window");
  Object.defineProperty(globalThis, "window", { configurable: true, value: { localStorage: {
    getItem: (key) => contents.get(key) ?? null, setItem: (key, value) => contents.set(key, value),
  } } });
  try {
    assert.deepEqual(readSitesOrder(), ["builtin-a", "custom-b"]);
    saveSitesOrder(["custom-b"]);
    assert.deepEqual(readSitesOrder(), ["custom-b"]);
  } finally {
    if (original) Object.defineProperty(globalThis, "window", original);
    else delete globalThis.window;
  }
});
