// 职责：验证菜单边界、侧栏比例、提示时限及音量反馈。
// 输入：生产逻辑与可控的视口、批次 ID 和时间戳。
// 输出：交互边界和恢复状态的确定性回归断言。
import test from "node:test";
import assert from "node:assert/strict";
import { menuPosition } from "../src/lib/menuPosition.ts";
import { DEFAULT_TAG_RATIO, tagHeight } from "../src/lib/folderSidebar.ts";
import { readBatchIds, noticeClock } from "../src/lib/mcpNotice.ts";
import { feedbackRemaining } from "../src/lib/volume.ts";

test("menus remain at the anchor, flip at the far edge and clamp at the near edge", () => {
  assert.equal(menuPosition(100, 212, 800), 100);
  assert.equal(menuPosition(790, 212, 800), 578);
  assert.equal(menuPosition(780, 784, 800), 8);
  assert.equal(menuPosition(-20, 200, 800), 8);
});

test("tag divider reserves both minimums, scales with available height and resets", () => {
  assert.equal(tagHeight(508, -1), 100);
  assert.equal(tagHeight(508, 2), 400);
  assert.equal(tagHeight(508, DEFAULT_TAG_RATIO), 160);
  assert.equal(tagHeight(1008, DEFAULT_TAG_RATIO), 320);
  assert.equal(tagHeight(208, 0.9), 100);
});

test("MCP read IDs survive serialization and recover from malformed local storage", () => {
  const ids = readBatchIds('["first",null,"first",7,""]');
  assert.deepEqual([...ids], ["first"]);
  ids.add("second");
  assert.deepEqual(readBatchIds(JSON.stringify([...ids])), ids);
  for (const raw of [null, "broken", "{}", "true"]) assert.equal(readBatchIds(raw).size, 0);
});

test("MCP timeout uses nine visible seconds across repeated pauses", () => {
  const clock = noticeClock();
  assert.equal(clock.resume(1000), 9000);
  clock.pause(4000);
  clock.pause(6000);
  assert.equal(clock.resume(20000), 6000);
  assert.equal(clock.resume(21000), 5000);
  clock.pause(22000);
  assert.equal(clock.resume(35000), 4000);
  assert.equal(clock.resume(39000), 0);
});

test("in-button volume feedback expires at 800 ms after the latest adjustment", () => {
  assert.equal(feedbackRemaining(100, 100), 800);
  assert.equal(feedbackRemaining(100, 899), 1);
  assert.equal(feedbackRemaining(100, 900), 0);
  assert.equal(feedbackRemaining(800, 900), 700);
});
