// 职责：同一个试听槽位换用新 DOM 节点时，同步更新 React 媒体引用。
// 输入：已接管到 Web Audio 的媒体需要换到不支持 CORS 的原生播放。
// 输出：只替换对应槽位；React 在同一次提交中移走旧节点并注册新节点。
import { useSyncExternalStore } from "react";
import { flushSync } from "react-dom";

type Slot = "video" | "audio";
const keys = { video: 0, audio: 0 };
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};

export function useMediaElementKey(slot: Slot): number {
  return useSyncExternalStore(subscribe, () => keys[slot]);
}

export function replaceMediaElement(slot: Slot): void {
  flushSync(() => {
    keys[slot]++;
    listeners.forEach((listener) => listener());
  });
}
