// 职责：统一全局快捷键的文本焦点保护和输入法组合状态。
// 输入：按键目标、当前焦点、键盘标志及窗口组合事件。
// 输出：是否应保留原生编辑行为，以及可随监听器卸载的组合状态。
export function isTypingTarget(target: EventTarget | null): boolean {
  if (typeof HTMLElement === "undefined" || !(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
}

export function hasTypingFocus(target: EventTarget | null, focused: EventTarget | null): boolean {
  return isTypingTarget(target) || isTypingTarget(focused);
}

export function composingKey(event: Pick<KeyboardEvent, "isComposing" | "keyCode">): boolean {
  return event.isComposing || event.keyCode === 229;
}

export function watchHotkeyComposition(target: EventTarget) {
  let composing = false;
  const listeners = new AbortController();
  const start = () => { composing = true; };
  const reset = () => { composing = false; };
  const { signal } = listeners;
  target.addEventListener("compositionstart", start, { capture: true, signal });
  target.addEventListener("compositionend", reset, { capture: true, signal });
  target.addEventListener("blur", reset, { signal });
  return {
    isComposing: (event: Pick<KeyboardEvent, "isComposing" | "keyCode">) => composing || composingKey(event),
    dispose: () => { listeners.abort(); reset(); },
  };
}
