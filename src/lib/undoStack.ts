// 职责：维护有限撤销历史及互斥的回放操作。
// 输入：具名动作、库作用域及用户回放方向。
// 输出：仅在回放成功后移动历史项的确定状态。
export type UndoAction = { id?: string; label: string; undo(): Promise<unknown>; redo?: () => Promise<unknown> };
export type HistoryDirection = "undo" | "redo";
export const HISTORY_LIMIT = 30;

export function createUndoStack() {
  let scope = -1;
  let undo: UndoAction[] = [];
  let redo: UndoAction[] = [];
  let busy = false;
  const enter = (next: number) => {
    if (next !== scope) { scope = next; undo = []; redo = []; }
  };
  function record(at: number, action: UndoAction) {
    if (at !== scope) return;
    undo.push(action);
    if (undo.length > HISTORY_LIMIT) undo.shift();
    redo = [];
  }
  async function exclusive<T>(at: number, work: () => Promise<T>): Promise<T> {
    if (at !== scope || busy) throw new Error("操作正在进行，请稍后重试。");
    busy = true;
    try { return await work(); } finally { busy = false; }
  }
  async function replay(at: number, direction: HistoryDirection) {
    const from = direction === "undo" ? undo : redo;
    const to = direction === "undo" ? redo : undo;
    const action = from[from.length - 1];
    if (busy || !action || at !== scope) return null;
    await exclusive(at, async () => {
      await action[direction]!();
      if (at !== scope) return;
      const index = from.indexOf(action);
      if (index >= 0) from.splice(index, 1);
      if (index >= 0 && action.redo && to === (direction === "undo" ? redo : undo)) to.push(action);
    });
    return at === scope ? action : null;
  }
  function forget(id: string) {
    for (const list of [undo, redo]) {
      const index = list.findIndex((item) => item.id === id);
      if (index >= 0) list.splice(index, 1);
    }
  }
  return { enter, record, exclusive, replay, forget, counts: () => ({ undo: undo.length, redo: redo.length, busy }) };
}
