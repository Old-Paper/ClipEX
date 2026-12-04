// 职责：验证全局快捷键共用的焦点与输入法保护。
// 输入：合成焦点目标、键盘标志和组合事件。
// 输出：Node 离线断言，不挂载应用或访问真实素材。
import assert from "node:assert/strict";
import test from "node:test";
import { hotkey } from "../src/lib/hotkeyMap.ts";
import { composingKey, hasTypingFocus, watchHotkeyComposition } from "../src/lib/hotkeyProtection.ts";

const plainKey = { isComposing: false, keyCode: 0 };

test("editable keyboard targets and focused controls keep native editing", (t) => {
  class ElementStub extends EventTarget {
    constructor(tagName, isContentEditable = false) {
      super();
      this.tagName = tagName;
      this.isContentEditable = isContentEditable;
    }
  }
  const saved = Object.getOwnPropertyDescriptor(globalThis, "HTMLElement");
  Object.defineProperty(globalThis, "HTMLElement", { value: ElementStub, configurable: true });
  t.after(() => {
    if (saved) Object.defineProperty(globalThis, "HTMLElement", saved);
    else delete globalThis.HTMLElement;
  });

  const button = new ElementStub("BUTTON");
  for (const editor of [new ElementStub("INPUT"), new ElementStub("TEXTAREA"),
    new ElementStub("SELECT"), new ElementStub("DIV", true)]) {
    assert.equal(hasTypingFocus(editor, button), true);
    assert.equal(hasTypingFocus(button, editor), true);
    assert.equal(hotkey({ key: "Delete" }, hasTypingFocus(button, editor)), undefined);
    assert.equal(hotkey({ key: "Escape" }, hasTypingFocus(editor, button)), "escape");
  }
  assert.equal(hasTypingFocus(new EventTarget(), null), false);
  assert.equal(hasTypingFocus(button, null), false);
  assert.equal(hotkey({ key: "Delete" }, hasTypingFocus(button, null)), "trash");
});

test("native composition flag and legacy keyCode independently block hotkeys", () => {
  assert.equal(composingKey({ ...plainKey, isComposing: true }), true);
  assert.equal(composingKey({ ...plainKey, keyCode: 229 }), true);
  assert.equal(composingKey(plainKey), false);
});

test("composition events keep unflagged hotkeys blocked until end or window blur", (t) => {
  const target = new EventTarget();
  const tracker = watchHotkeyComposition(target);
  t.after(tracker.dispose);
  assert.equal(tracker.isComposing(plainKey), false);
  for (const clear of ["compositionend", "blur"]) {
    target.dispatchEvent(new Event("compositionstart"));
    assert.equal(tracker.isComposing(plainKey), true);
    target.dispatchEvent(new Event(clear));
    assert.equal(tracker.isComposing(plainKey), false);
    assert.equal(tracker.isComposing({ ...plainKey, keyCode: 229 }), true);
  }
});

test("disposed composition watchers stop reacting and remounts start clean", (t) => {
  const target = new EventTarget();
  const old = watchHotkeyComposition(target);
  target.dispatchEvent(new Event("compositionstart"));
  old.dispose();
  const current = watchHotkeyComposition(target);
  t.after(current.dispose);
  assert.equal(current.isComposing(plainKey), false);
  target.dispatchEvent(new Event("compositionstart"));
  assert.equal(current.isComposing(plainKey), true);
  assert.equal(old.isComposing(plainKey), false);
});
