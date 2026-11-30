// 职责：协调星级写入、元数据回执与分页重校验，不重置滚动。
// 输入：已选素材 ID、目标星级、备注/标签回执与当前组合筛选。
// 输出：串行星级保存、按 ID 就地更新和相关查询刷新。
import { useCallback, useLayoutEffect, useRef } from "react";
import { errorText } from "../api/ipc";
import { editWithHistory } from '../lib/editHistory';
import type { useUndoRedo } from './useUndoRedo';
import { notify } from "../lib/notice";
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import type { NoteSaveResult } from "../types/generated/NoteSaveResult";
import type { AssetPages, CardFilters } from "./useAssetPages";

export function useAssetEdits(
  { patch, reconcile }: AssetPages,
  filters: CardFilters,
  refreshTags: () => Promise<void>,
  scopeEpoch: number,
  readScope: ScopeReader, history: ReturnType<typeof useUndoRedo>,
) {
  const conditions = useRef(filters);
  useLayoutEffect(() => { conditions.current = filters; }, [filters]);
  const onRate = async (ids: readonly string[], rating: number) => {
    try {
      const count = await editWithHistory(history, ids, { field: "rating", rating });
      if (!isCurrentScope(readScope, scopeEpoch)) return;
      patch([...ids], { rating });
      if (ids.length > 1) notify(`已更新 ${count} 项星级`);
    } catch (error) {
      if (isCurrentScope(readScope, scopeEpoch)) notify(`星级保存未全部完成：${errorText(error)}`, "error");
    } finally {
      if (isCurrentScope(readScope, scopeEpoch)) reconcile();
    }
  };
  const onNoteSaved = useCallback((id: string, result: NoteSaveResult) => {
    if (!isCurrentScope(readScope, scopeEpoch)) return;
    patch([id], { has_note: result.has_note });
    const { search_text, only_with_notes } = conditions.current;
    if (search_text || only_with_notes) reconcile();
  }, [patch, reconcile, readScope, scopeEpoch]);

  const onTagsChanged = useCallback(() => {
    void refreshTags();
    if (conditions.current.tag_prefix) reconcile();
  }, [refreshTags, reconcile]);
  return { onRate, onNoteSaved, onTagsChanged };
}
