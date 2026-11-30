// 职责：验证本地检索与显式语义请求的边界及过期回执判断。
// 输入：合成查询、筛选和扩写快照。
// 输出：离线 Node 断言，不启动应用或调用任何端点。
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  canReuseExpansion, expansionTerms, isCurrentSearch, makeLocalSearchRequest, makeSemanticSearchRequest,
  removeExpansionTerm, searchReasonText, usesLocalAi,
} from "../src/ai/searchRules.mjs";

const query = { root_id: "root-a", media_type: "audio", search_text: "宁静钢琴", offset: 0, limit: 100 };
const expansion = { categories: ["BGM"], moods: ["安静"], keywords: ["钢琴"] };
const snapshot = { scopeEpoch: 1, revision: 1, draft: query.search_text, category: "BGM", mood: null, filterKey: "active" };

test("text and facet-only searches use the local index, ordinary browsing does not", () => {
  assert.equal(usesLocalAi(null, null, null), false);
  assert.equal(usesLocalAi(" \n ", null, null), false);
  assert.equal(usesLocalAi(query.search_text, null, null), true);
  assert.equal(usesLocalAi(null, "BGM", null), true);
  assert.equal(usesLocalAi(null, null, "安静"), true);
});

test("only explicit search requests semantic mode; later pages carry local expansion", () => {
  assert.deepEqual(makeSemanticSearchRequest(query, "BGM", null), {
    query, category: "BGM", mood: null, mode: "semantic", expansion: null,
  });
  const later = { ...query, offset: 100 };
  assert.deepEqual(makeLocalSearchRequest(later, "BGM", null, expansion), {
    query: later, category: "BGM", mood: null, mode: "local", expansion,
  });
  assert.deepEqual(makeLocalSearchRequest(query, null, "安静", null), {
    query, category: null, mood: "安静", mode: "local", expansion: null,
  });
});

test("a semantic response is stale after query, scope, or filter changes", () => {
  assert.equal(isCurrentSearch(snapshot, { ...snapshot }), true);
  for (const change of [{ scopeEpoch: 2 }, { revision: 2 }, { draft: "快节奏" }, { mood: "安静" }, { category: null }, { filterKey: "folder" }]) {
    assert.equal(isCurrentSearch(snapshot, { ...snapshot, ...change }), false);
  }
  assert.equal(isCurrentSearch(snapshot, null), false);
});

test("an expansion can be reused only with the same draft and scope", () => {
  assert.equal(canReuseExpansion(snapshot, 1, " 宁静钢琴 "), true);
  assert.equal(canReuseExpansion(snapshot, 2, "宁静钢琴"), false);
  assert.equal(canReuseExpansion(snapshot, 1, "快节奏"), false);
  assert.equal(canReuseExpansion(null, 1, "宁静钢琴"), false);
});

test("expansion chips deduplicate equivalent labels; removal changes only local search", () => {
  const receipt = { categories: ["BGM"], moods: ["　安静 ", ""], keywords: [" ＢＧＭ", "钢琴", "安静"] };
  assert.deepEqual(expansionTerms(receipt), ["BGM", "安静", "钢琴"]);
  const afterCategory = removeExpansionTerm(receipt, "BGM");
  assert.deepEqual(afterCategory, { categories: [], moods: ["安静"], keywords: ["钢琴", "安静"] });
  const afterMood = removeExpansionTerm(afterCategory, "安静");
  assert.deepEqual(makeLocalSearchRequest(query, null, null, afterMood).expansion, {
    categories: [], moods: [], keywords: ["钢琴"],
  });
  assert.equal(removeExpansionTerm(afterMood, "钢琴"), null);
  assert.deepEqual(expansionTerms(receipt), ["BGM", "安静", "钢琴"]);
});

test("reason presentation keeps ranked text, removes duplicates and caps at three", () => {
  assert.equal(searchReasonText([" AI 类型：BGM ", "", "AI 类型：ＢＧＭ", " AI 情绪：安静 ", "AI 关键词：钢琴", "文件名：test"]),
    "AI 类型：BGM · AI 情绪：安静 · AI 关键词：钢琴");
  assert.equal(searchReasonText(undefined), "");
});
