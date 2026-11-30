// 职责：定义本地输入调度、模式切换及请求代数判定。
// 输入：输入事件、关键词版本、库代数和请求结果。
// 输出：无 IPC 副作用的搜索动作、状态和接力条件。
export const LOCAL_SEARCH_DELAY_MS = 150;
export type SearchMode = "idle" | "local" | "ai";
export interface SearchTicket { revision: number; scopeEpoch: number }

export function searchMode(draft: string, semantic: boolean): SearchMode {
  return !draft.trim() ? "idle" : semantic ? "ai" : "local";
}

export function searchKey(event: { key: string; ctrlKey: boolean; altKey?: boolean; metaKey?: boolean; isComposing: boolean }) {
  if (event.isComposing || event.key !== "Enter" || event.altKey || event.metaKey) return null;
  return event.ctrlKey ? "ai" : "local";
}

export function scheduleLocalSearch<T>(run: () => void, schedule: (fn: () => void, ms: number) => T, cancel: (id: T) => void) {
  const id = schedule(run, LOCAL_SEARCH_DELAY_MS);
  return () => cancel(id);
}

export function isSearchTicketCurrent(captured: SearchTicket, current: SearchTicket) {
  return captured.revision === current.revision && captured.scopeEpoch === current.scopeEpoch;
}

export function showAiHandoff(mode: SearchMode, total: number | null, loading: boolean, error: string | null, settled: boolean, currentResult: boolean) {
  return settled && currentResult && mode === "local" && total === 0 && !loading && !error;
}
