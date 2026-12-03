// 职责：离线检验导入回执及视口/悬停调度契约。
// 输入：合成导入结果、虚拟行、待补卡片和可控调度器。
// 输出：Node TAP 断言，不访问 Tauri、网络或素材库。
import assert from "node:assert/strict";
import { test } from "node:test";
import { consumeImportReceipt } from "../src/lib/importFeedback.ts";
import { createMediaPriority, visiblePendingIds } from "../src/lib/mediaPriority.ts";

const card = (asset_id, thumb_status = "pending") => ({ asset_id, thumb_status });
const row = (index, start, end) => ({ index, start, end });

test("visible priority excludes overscan, terminal thumbnails and hidden panes", () => {
  const cards = [card("overscan"), card("pending"), card("ready", "ready"), card("unprobed", null),
    card("failed", "failed"), card("bottom")];
  const rows = cards.map((_, index) => row(index, index * 20, (index + 1) * 20));
  assert.deepEqual(visiblePendingIds(cards, rows, 20, 80), ["pending", "unprobed"]);
  assert.deepEqual(visiblePendingIds(cards, rows, 0, 0), []);
});

test("viewport hints coalesce, deduplicate, and stay bounded; hover jumps the queue", () => {
  const sent = [], scheduled = [];
  const priority = createMediaPriority((ids, hover) => sent.push([ids, hover]), (fn) => scheduled.push(fn));
  priority.viewport("browse", ["initial"]);
  priority.viewport("browse", ["shared", "visible"]);
  priority.viewport("inbox", ["shared", ...Array.from({ length: 100 }, (_, i) => `extra-${i}`)]);
  assert.equal(sent.length, 0);
  assert.equal(scheduled.length, 1);
  priority.enter("inbox", "hover");
  assert.equal(sent[0][0].length, 64);
  assert.deepEqual(sent[0][0].slice(0, 3), ["shared", "visible", "extra-0"]);
  assert.equal(sent[0][1], "hover");
  scheduled.shift()();
  assert.equal(sent.length, 1);
  priority.leave("browse", "hover");
  assert.equal(scheduled.length, 0);
  priority.viewport("inbox", []);
  scheduled.shift()();
  assert.deepEqual(sent[1], [["shared", "visible"], null]);
  priority.viewport("browse", []);
  scheduled.shift()();
  assert.deepEqual(sent[2], [[], null]);
});

test("picker cancellation is silent; two selected files trigger one quiet index refresh", () => {
  const calls = [];
  const actions = {
    refreshRoots: () => calls.push("roots"), refreshIndexed: () => calls.push("index"),
    notify: (...args) => calls.push(args),
  };
  const empty = { copied: 0, in_place: 0, mounted: 0, mounted_root_ids: [], skipped: 0, locked_sources: 0, warnings: [] };
  consumeImportReceipt(null, actions);
  assert.deepEqual(calls, []);
  consumeImportReceipt({ ...empty, copied: 2 }, actions);
  assert.deepEqual(calls.splice(0), ["index", ["已导入 2 个文件", "info"]]);
  consumeImportReceipt({ ...empty, in_place: 1, locked_sources: 1 }, actions);
  assert.deepEqual(calls.splice(0), ["index", ["1 个文件已在目标目录，已刷新索引，1 个源文件被占用，未入库；解除占用后请重新拖入或选择", "error"]]);
  consumeImportReceipt({ ...empty, locked_sources: 2 }, actions);
  assert.deepEqual(calls, [["2 个源文件被占用，未入库；解除占用后请重新拖入或选择", "error"]]);
});
