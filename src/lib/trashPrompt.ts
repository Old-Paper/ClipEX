// 职责：为回收站操作提供应用内确认，替代被 ACL 拒绝的原生 window.confirm。
// 输入：确认文案；用户在应用内模态中的确认或取消。
// 输出：可等待的布尔结果，以及供模态订阅的待确认状态。
import { useSyncExternalStore } from "react";

export interface TrashPrompt {
  id: number;
  message: string;
  settle: (approved: boolean) => void;
}

let seq = 0;
let current: TrashPrompt | null = null;
const listeners = new Set<() => void>();

function emit(): void {
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

// tauri-plugin-dialog 的注入脚本把 window.confirm 换成了异步的
// plugin:dialog|message 调用，而本应用的 capability 不含 dialog 权限，
// 该调用被 ACL 拒绝后 Promise 直接 reject，确认因此永不放行。
export function confirmTrashAction(message: string): Promise<boolean> {
  current?.settle(false);
  return new Promise<boolean>((resolve) => {
    const prompt: TrashPrompt = {
      id: ++seq,
      message,
      settle(approved) {
        if (current !== prompt) return;
        current = null;
        emit();
        resolve(approved);
      },
    };
    current = prompt;
    emit();
  });
}

export function settleTrashPrompt(approved: boolean): void {
  current?.settle(approved);
}

export function useTrashPrompt(): TrashPrompt | null {
  return useSyncExternalStore(subscribe, () => current);
}
