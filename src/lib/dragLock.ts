// 职责：使目录拖动、素材原生拖出与系统文件拖入互斥。
// 输入：拖动发起方及其生命周期结束信号。
// 输出：同步获取的独占租约与拖动持有者变化订阅。
export type DragOwner = "folder" | "asset" | "external" | "inbox" | "marquee";

let active: { owner: DragOwner } | null = null;
const listeners = new Set<(owner: DragOwner | null) => void>();

export function getDragOwner(): DragOwner | null {
  return active?.owner ?? null;
}

export function acquireDrag(owner: DragOwner): (() => void) | null {
  if (active !== null) return null;
  const lease = { owner };
  active = lease;
  for (const listener of listeners) listener(owner);
  return () => {
    if (active !== lease) return;
    active = null;
    for (const listener of listeners) listener(null);
  };
}

export function subscribeDragOwner(listener: (owner: DragOwner | null) => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}
