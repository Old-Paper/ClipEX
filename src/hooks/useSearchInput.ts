// 职责：管理本地搜索输入，编辑时立即撤销旧结果资格。
// 输入：输入框文本、立即搜索和范围清理指令。
// 输出：即时草稿、已调度文本和同步可读的请求代数。
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { scheduleLocalSearch } from "../lib/searchMode";

export function useSearchInput() {
  const [draft, setDraft] = useState({ text: "", revision: 0 });
  const [settled, setSettled] = useState(draft);
  const current = useRef(draft);
  const readSearchRevision = useCallback(() => current.current.revision, []);
  const update = useCallback((text: string, immediate: boolean) => {
    const next = { text, revision: current.current.revision + 1 };
    current.current = next;
    setDraft(next);
    if (immediate || !text.trim()) setSettled(next);
  }, []);
  const setSearchDraft = useCallback((text: string) => update(text, false), [update]);
  const clearSearch = useCallback(() => update("", true), [update]);
  const runLocalSearch = useCallback(() => update(current.current.text, true), [update]);

  useLayoutEffect(() => {
    if (settled.revision === draft.revision) return;
    return scheduleLocalSearch(() => {
      if (current.current === draft) setSettled(draft);
    }, window.setTimeout.bind(window), window.clearTimeout.bind(window));
  }, [draft, settled]);

  return { searchDraft: draft.text, searchText: settled.text.trim() || null, searchRevision: draft.revision,
    searchSettled: settled.revision === draft.revision, readSearchRevision, setSearchDraft, clearSearch, runLocalSearch };
}
