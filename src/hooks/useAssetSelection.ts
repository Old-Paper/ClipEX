// 职责：维护当前查询的选择、锚点和可取消的全量 ID 收集。
// 输入：分页视图与 Win11 点击、框选及快捷键动作。
// 输出：当前选择 ID（包含未加载卡片）、主卡片与动作。
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { notify } from "../lib/notice";
import { EMPTY_SELECTION, clickSelection, marqueeSelection, singleSelection, type Modifiers, type Selection } from "../lib/selection";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { AssetPages } from "./useAssetPages";

export function useAssetSelection({ items, epoch, collectIds }: AssetPages) {
  const [state, setState] = useState<Selection>(EMPTY_SELECTION);
  const ticket = useRef(0);
  const pending = useRef(false);
  const indices = useMemo(() => new Map(items.map((card, i) => [card.asset_id, i])), [items]);
  const stopSelectAll = useCallback(() => { ticket.current++; pending.current = false; }, []);
  const clear = useCallback(() => { stopSelectAll(); setState(EMPTY_SELECTION); }, [stopSelectAll]);
  useLayoutEffect(() => { clear(); return stopSelectAll; }, [epoch, clear, stopSelectAll]);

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
      const ids = await collectIds(valid);
      if (!ids || !valid()) return;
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
  const card = index === undefined ? null : items[index];
  const idList = useMemo(() => [...state.ids], [state.ids]);
  return { selectedIds: state.ids, idList, card, select, click, cancelMulti, selectAll, marquee, clear, stopSelectAll };
}
