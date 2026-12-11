// 职责：验证参照 Pr 默认键位的面板快捷键与快速查看走带键映射。
// 输入：合成的键盘事件字段（code、key 与修饰键）。
// 输出：Node 离线断言；不挂载应用，不与既有 HOTKEY_MAP 冲突。
import assert from "node:assert/strict";
import test from "node:test";
import { hotkey } from "../src/lib/hotkeyMap.ts";
import { nextShuttleRate, panelHotkey, PANEL_HOTKEYS, transportKey } from "../src/lib/panelHotkeys.ts";

const key = (code, extra = {}) => ({ code, key: "", ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...extra });

test("panel hotkeys follow Premiere Pro project panel defaults", () => {
  assert.equal(panelHotkey(key("PageUp", { ctrlKey: true })), "listView");
  assert.equal(panelHotkey(key("PageDown", { ctrlKey: true })), "gridView");
  assert.equal(panelHotkey(key("BracketRight", { shiftKey: true, key: "}" })), "thumbLarger");
  assert.equal(panelHotkey(key("BracketLeft", { shiftKey: true, key: "{" })), "thumbSmaller");
  assert.equal(panelHotkey(key("KeyI", { ctrlKey: true })), "import");
  assert.equal(panelHotkey(key("Slash", { ctrlKey: true })), "newFolder");
  assert.equal(panelHotkey(key("Backquote")), "maximize");
  assert.equal(panelHotkey(key("KeyK", { ctrlKey: true, altKey: true })), "shortcuts");
});

test("panel hotkeys require exact modifiers and ignore the meta key", () => {
  assert.equal(panelHotkey(key("BracketRight")), undefined);
  assert.equal(panelHotkey(key("PageUp")), undefined);
  assert.equal(panelHotkey(key("KeyI")), undefined);
  assert.equal(panelHotkey(key("Backquote", { ctrlKey: true })), undefined);
  assert.equal(panelHotkey(key("KeyI", { ctrlKey: true, metaKey: true })), undefined);
});

test("panel hotkeys never shadow an existing asset hotkey", () => {
  const sample = { PageUp: "PageUp", PageDown: "PageDown", BracketRight: "}", BracketLeft: "{", KeyI: "i", Slash: "/", Backquote: "`", KeyK: "k" };
  for (const chord of Object.keys(PANEL_HOTKEYS)) {
    const parts = chord.split("+");
    const code = parts.pop();
    const event = { key: sample[code], ctrlKey: parts.includes("Ctrl"), altKey: parts.includes("Alt"), shiftKey: parts.includes("Shift"), metaKey: false };
    assert.equal(hotkey(event, false), undefined, chord);
  }
});

test("transport keys map J/K/L and Home/End only without modifiers", () => {
  assert.equal(transportKey(key("KeyJ")), "back");
  assert.equal(transportKey(key("KeyK")), "pause");
  assert.equal(transportKey(key("KeyL")), "forward");
  assert.equal(transportKey(key("Home")), "start");
  assert.equal(transportKey(key("End")), "end");
  assert.equal(transportKey(key("KeyL", { shiftKey: true })), undefined);
  assert.equal(transportKey(key("KeyK", { ctrlKey: true, altKey: true })), undefined);
  assert.equal(transportKey(key("KeyT")), undefined);
});

test("repeated L steps through shuttle rates and holds the top speed", () => {
  assert.equal(nextShuttleRate(1), 2);
  assert.equal(nextShuttleRate(2), 4);
  assert.equal(nextShuttleRate(4), 4);
  assert.equal(nextShuttleRate(0.5), 1);
});
