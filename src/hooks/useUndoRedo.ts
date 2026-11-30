// 职责：连接当前库与统一撤销栈，给用户反馈回放结果。
// 输入：实时作用域、回放刷新回调及已成功的写入。
// 输出：受锁保护的记账、撤销及重做操作。
import { createContext, useContext, useRef } from "react";
import { createUndoStack, type HistoryDirection, type UndoAction } from "../lib/undoStack";
import { notify } from "../lib/notice";
import type { ScopeReader } from "../lib/workspaceTabs";

export function useUndoRedo(readScope: ScopeReader, refreshed: () => void) {
  const stack = useRef(createUndoStack()).current;
  const at = () => {
    const epoch = readScope().scopeEpoch;
    stack.enter(epoch);
    return epoch;
  };
  const record = (scope: number, action: UndoAction) => {
    at();
    stack.record(scope, action);
  };
  const replay = async (direction: HistoryDirection) => {
    const scope = at();
    try {
      const item = await stack.replay(scope, direction);
      if (!item || at() !== scope) return;
      refreshed();
      const prefix = direction === "undo" ? "已撤销" : "已重做";
      notify(`${prefix}：${item.label}${item.redo ? "" : "（不支持重做）"}`, "success", 2000);
    } catch {
      if (at() === scope) notify("操作未完成，历史位置未改变。请刷新后重试。", "error");
    }
  };
  return { at, record, replay, forget: stack.forget, exclusive: <T,>(scope: number, work: () => Promise<T>) => {
    at();
    return stack.exclusive(scope, work);
  } };
}
export const UndoContext = createContext<ReturnType<typeof useUndoRedo> | null>(null);
export const useUndo = () => useContext(UndoContext);
