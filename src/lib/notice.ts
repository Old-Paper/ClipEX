// 职责：应用级轻量通知总线（错误/提示），避免层层传递回调。
// 输入：普通提示或必须完整展示的排队提示。
// 输出：useNotice 订阅当前通知；自动过期，无持久化。
import { useSyncExternalStore } from "react";

export interface Notice {
  id: number;
  text: string;
  tone: "info" | "success" | "error";
  duration?: number;
}

let current: Notice | null = null;
let seq = 0;
let timer: number | undefined;
let showingQueued = false;
const queue: Notice[] = [];
const listeners = new Set<() => void>();

function emit(): void {
  listeners.forEach((listener) => listener());
}

function show(notice: Notice, queued: boolean): void {
  current = notice;
  showingQueued = queued;
  window.clearTimeout(timer);
  timer = window.setTimeout(dismissNotice, notice.duration ?? (notice.tone === "error" ? 6000 : 3500));
  emit();
}

export function notify(text: string, tone: Notice["tone"] = "info", duration?: number): void {
  const notice = { id: ++seq, text, tone, duration };
  if (showingQueued) queue.push(notice);
  else show(notice, false);
}

// The scan/mount summary and a one-time event may arrive in either order.
export function notifyQueued(text: string): void {
  const notice: Notice = { id: ++seq, text, tone: "info" };
  if (current) queue.push(notice);
  else show(notice, true);
}

export function dismissNotice(): void {
  const next = queue.shift();
  if (next) show(next, true);
  else {
    window.clearTimeout(timer);
    current = null;
    showingQueued = false;
    emit();
  }
}

export function useNotice(): Notice | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => current,
  );
}
