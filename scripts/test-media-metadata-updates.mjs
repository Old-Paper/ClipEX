// 职责：离线回归已提交媒体事件的作用域、字段补丁和在途覆盖。
// 输入：合成卡片、查询和媒体事件。
// 输出：Node TAP 断言；失败时返回非零状态。
import assert from "node:assert/strict";
import { test } from "node:test";
import { applyCardPatches, mergeCardPatches, planMediaUpdates } from "../src/lib/mediaMetadataUpdates.ts";

const query = { root_id: "A", folder_rel_path: "Clips", include_subfolders: false, media_type: null };
const update = (asset_id, extra = {}) => ({ asset_id, root_id: "A", rel_path: `clips/${asset_id}.mp4`,
  media_type: "video", width: 1920, height: 1080, duration_ms: 2500, thumb_status: "ready",
  thumb_rel_path: "cache/example.webp", indexed_at: 12345, inserted: false, ...extra });
const card = (asset_id) => ({ asset_id, media_type: "video", width: null, height: null, duration_ms: null,
  thumb_status: "pending", thumb_rel_path: null, rating: 4, has_note: true, file_name: `${asset_id}.mp4`, ext: "mp4", size_bytes: "421" });

test("loaded IDs patch in place without touching the index, sort order or user metadata", () => {
  const cards = [card("one"), card("two"), card("three")];
  const { patches, reconcile } = planMediaUpdates(query, new Set(cards.map((item) => item.asset_id)), [update("two")]);
  assert.equal(reconcile, false);
  const next = applyCardPatches(cards, patches);
  assert.deepEqual(next.map((item) => item.asset_id), ["one", "two", "three"]);
  assert.strictEqual(next[0], cards[0]);
  assert.strictEqual(next[2], cards[2]);
  assert.deepEqual(next[1], { ...cards[1], width: 1920, height: 1080, duration_ms: 2500,
    thumb_status: "ready", thumb_rel_path: "cache/example.webp" });
  assert.strictEqual(applyCardPatches(next, patches), next);
});

test("an absent ID reconciles only for the selected root and exact directory scope", () => {
  const events = [update("wrong-root", { root_id: "B" }), update("nested", { rel_path: "Clips/nested/x.mp4" }),
    update("lookalike", { rel_path: "Clips-extra/x.mp4" }), update("top", { rel_path: "top.mp4" })];
  assert.equal(planMediaUpdates(query, new Set(), events).reconcile, false);
  assert.deepEqual([...planMediaUpdates({ ...query, include_subfolders: true }, new Set(), events).patches.keys()], ["nested"]);
  assert.deepEqual([...planMediaUpdates({ ...query, folder_rel_path: null }, new Set(), events).patches.keys()], ["top"]);
  assert.deepEqual([...planMediaUpdates({ ...query, root_id: null, folder_rel_path: null }, new Set(), events).patches.keys()],
    ["wrong-root", "nested", "lookalike", "top"]);
  const result = planMediaUpdates(query, new Set(), [update("new", { rel_path: "CLIPS\\new.mp4", inserted: true })]);
  assert.deepEqual([...result.patches.keys()], ["new"]);
  assert.equal(result.reconcile, true);
});

test("ordinary unloaded enrichments do not rescan already loaded pages; ID rebind does", () => {
  assert.equal(planMediaUpdates(query, new Set(["old"]), [update("later")]).reconcile, false);
  assert.equal(planMediaUpdates(query, new Set(["replacement"]), [update("replacement", {
    inserted: true, replaced_asset_id: "old",
  })]).reconcile, true);
});

test("metadata-sensitive filters and sorts quietly reconcile possible membership changes", () => {
  const loaded = new Set(["clip"]);
  const delta = update("clip", { duration_ms: null, thumb_status: "failed", thumb_rel_path: null });
  for (const filter of [{ media_type: "video" }, { media_kinds: ["video"] }, { duration_min_secs: 1 },
    { duration_max_secs: 0 }, { sort_field: "kind" }, { sort_field: "duration" }, { color_lab: { l: 50, a: 0, b: 0 } },
    { copyright_statuses: [null] }]) {
    assert.equal(planMediaUpdates({ ...query, ...filter }, loaded, [delta]).reconcile, true);
  }
});

test("events override stale in-flight results without losing parallel note or rating edits", () => {
  const pending = new Map();
  const loaded = new Set(["clip"]);
  mergeCardPatches(pending, new Map([["clip", { has_note: false, rating: 2 }]]));
  mergeCardPatches(pending, planMediaUpdates(query, loaded, [update("clip")]).patches);
  mergeCardPatches(pending, planMediaUpdates(query, loaded, [update("clip", {
    width: null, height: null, duration_ms: 3600, thumb_status: "failed", thumb_rel_path: null,
  })]).patches);
  const stale = [card("clip")];
  assert.deepEqual(applyCardPatches(stale, pending), [{ ...stale[0], has_note: false, rating: 2,
    duration_ms: 3600, thumb_status: "failed" }]);
  assert.strictEqual(applyCardPatches(stale, new Map()), stale);
});
