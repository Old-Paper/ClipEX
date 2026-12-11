// 职责：维护当前查询的选择、锚点和可取消的全量 ID 收集。
// 输入：分页视图与 Win11 点击、框选及快捷键动作。
// 输出：当前选择 ID（包含未加载卡片）、主卡片与动作。
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { errorText, getAssetDetail, isAssetNotFound } from "../api/ipc";
import { eligibleCopyrightIds, supportsCopyrightBadge } from "../lib/copyrightStatus";
import { notify } from "../lib/notice";
import { EMPTY_SELECTION, clickSelection, marqueeSelection, singleSelection, type Modifiers, type Selection } from "../lib/selection";
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { AssetPages } from "./useAssetPages";

export function useAssetSelection({ items, epoch, collectIds, currentResult }: AssetPages,
  indexRevision: number, scopeEpoch: number, readScope: ScopeReader) {
  const [state, setState] = useState<Selection>(EMPTY_SELECTION);
  const [collectedAv, setCollectedAv] = useState<ReadonlySet<string>>(() => new Set());
  const [outsidePage, setOutsidePage] = useState<{ card: AssetCardView; selection: Selection; revision: number }>();
  const ticket = useRef(0);
  const pending = useRef(false);
  const indices = useMemo(() => new Map(items.map((card, i) => [card.asset_id, i])), [items]);
  const stopSelectAll = useCallback(() => { ticket.current++; pending.current = false; }, []);
  const clear = useCallback(() => {
    stopSelectAll();
    setState(EMPTY_SELECTION);
    setCollectedAv((old) => old.size ? new Set() : old);
  }, [stopSelectAll]);
  useLayoutEffect(() => { clear(); return stopSelectAll; }, [epoch, clear, stopSelectAll]);

  // A quiet refresh can remove the primary card from the loaded window without deleting it.
  const absentId = currentResult && state.ids.size === 1 && state.active && !indices.has(state.active)
    ? state.active : null;
  useLayoutEffect(() => {
    if (!absentId) return;
    let live = true;
    const valid = () => live && isCurrentScope(readScope, scopeEpoch);
    const forget = () => {
      if (valid()) setState((old) => old === state ? EMPTY_SELECTION : old);
    };
    void getAssetDetail(absentId).then(
      (detail) => {
        if (detail.abs_path === null) forget();
        else if (valid()) {
          setOutsidePage({ card: detail.card, selection: state, revision: indexRevision });
        }
      },
      (error: unknown) => { if (isAssetNotFound(error)) forget(); },
    );
    return () => { live = false; };
  }, [absentId, state, epoch, indexRevision, scopeEpoch, readScope]);

  const select = useCallback((id: string) => {
    stopSelectAll();
    setState(singleSelection(id));
  }, [stopSelectAll]);
  const click = useCallback(({ asset_id: id }: AssetCardView, keys: Modifiers) => {
    stopSelectAll();
    setState((base) => {
      const start = base.anchor === null ? undefined : indices.get(base.anchor);
      const end = indices.get(id);
      const range = keys.shiftKey && start !== undefined && end !== undefined
        ? items.slice(Math.min(start, end), Math.max(start, end) + 1).map((item) => item.asset_id) : null;
      return clickSelection(base, id, keys, range);
    });
  }, [indices, items, stopSelectAll]);
  const marquee = useCallback((hits: ReadonlySet<string>, keys: Modifiers) => {
    stopSelectAll();
    setState((base) => marqueeSelection(base, hits, keys));
  }, [stopSelectAll]);

  const selectAll = useCallback(async () => {
    const request = ++ticket.current;
    pending.current = true;
    const valid = () => ticket.current === request;
    try {
      const av = new Set<string>();
      const ids = await collectIds(valid, (item) => {
        if (supportsCopyrightBadge(item.media_type)) av.add(item.asset_id);
      });
      if (!ids || !valid()) return;
      setCollectedAv(av);
      setState((base) => {
        const active = base.active && ids.has(base.active) ? base.active : ids.values().next().value ?? null;
        return { ids, active, anchor: active };
      });
    } catch (error) {
      if (valid()) notify(`无法全选：${errorText(error)}`, "error");
    } finally {
      if (valid()) pending.current = false;
    }
  }, [collectIds]);
  const cancelMulti = useCallback(() => {
    if (!pending.current && state.ids.size < 2) return false;
    const interrupted = pending.current;
    stopSelectAll();
    if (!interrupted) setState((old) => old.active ? singleSelection(old.active) : EMPTY_SELECTION);
    return true;
  }, [state.ids.size, stopSelectAll]);
  const index = state.active === null ? undefined : indices.get(state.active);
  const card = index !== undefined ? items[index] : currentResult && outsidePage?.selection === state
    && outsidePage.revision === indexRevision ? outsidePage.card : null;
  const idList = useMemo(() => [...state.ids], [state.ids]);
  const copyrightIds = useMemo(() => eligibleCopyrightIds(idList, (id) => {
    const position = indices.get(id);
    return position === undefined ? (card?.asset_id === id ? card.media_type : undefined) : items[position].media_type;
  }, collectedAv), [idList, indices, items, card, collectedAv]);
  return { selectedIds: state.ids, idList, copyrightIds, card, select, click, cancelMulti, selectAll, marquee, clear, stopSelectAll };
}
