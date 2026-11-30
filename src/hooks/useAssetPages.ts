// 职责：按组合筛选拉取及续载素材卡片，并就地同步元数据编辑。
// 输入：生成查询的筛选字段、扫描版本和带素材 ID 的编辑回执。
// 输出：分页状态、筛选 epoch、续载与保留滚动位置的重校验动作。
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { errorText, listAssetCards } from "../api/ipc";
import { PAGE_SIZE } from "../lib/media";
import { collectSelectionIds } from "../lib/selection";
import { isSearchTicketCurrent } from "../lib/searchMode";
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import { cancelHover } from "../preview/engine";
import type { AiSearchHit } from "../types/generated/AiSearchHit";
import type { AssetCardPage } from "../types/generated/AssetCardPage";
import type { AssetCardQuery } from "../types/generated/AssetCardQuery";
import type { AssetCardView } from "../types/generated/AssetCardView";

export type CardFilters = Omit<AssetCardQuery, "offset" | "limit">;
type MetadataPatch = Partial<Pick<AssetCardView, "has_note" | "rating" | "file_name">>;
export type CardPageLoader = (query: AssetCardQuery) => Promise<{
  page: AssetCardPage;
  reasons?: readonly AiSearchHit[];
}>;
const loadCards: CardPageLoader = async (query) => ({ page: await listAssetCards(query) });
const NO_REASONS: ReadonlyMap<string, readonly string[]> = new Map();

export interface AssetPages {
  items: AssetCardView[];
  reasons: ReadonlyMap<string, readonly string[]>;
  total: number | null;
  loading: boolean;
  error: string | null;
  hasMore: boolean;
  currentResult: boolean;
  epoch: number;
  loadMore: () => void;
  collectIds: (active: () => boolean) => Promise<Set<string> | null>;
  patch: (ids: readonly string[], patch: MetadataPatch) => void;
  reconcile: () => void;
}

export function useAssetPages(
  filters: CardFilters, reloadToken: number, scopeEpoch: number, readScope: ScopeReader, enabled: boolean,
  loadPage: CardPageLoader = loadCards, searchRevision = 0, readSearchRevision?: () => number,
): AssetPages {
  const [items, setItems] = useState<AssetCardView[]>([]);
  const [reasons, setReasons] = useState(NO_REASONS);
  const [total, setTotal] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [epoch, setEpoch] = useState(0);
  const [displayEpoch, setDisplayEpoch] = useState(scopeEpoch);
  const generation = useRef(0);
  const [completed, setCompleted] = useState<{ generation: number; revision: number; conditions: CardFilters } | null>(null);
  const busy = useRef(false);
  const nextOffset = useRef(0);
  const totalRef = useRef<number | null>(null);
  const query = useRef(filters);
  // Only patches newer than a page request can override that request. Keep no long-lived cache.
  const pendingPatches = useRef(new Map<string, MetadataPatch>());

  const fetchPages = useCallback(async (offset: number, until: number, gen: number) => {
    const valid = () => gen === generation.current && isCurrentScope(readScope, scopeEpoch)
      && isSearchTicketCurrent({ revision: searchRevision, scopeEpoch },
        { revision: readSearchRevision?.() ?? searchRevision, scopeEpoch });
    if (!enabled || !valid()) return;
    busy.current = true;
    setLoading(true);
    setError(null);
    const conditions = query.current;
    const patches = new Map<string, MetadataPatch>();
    pendingPatches.current = patches;
    let total = 0;
    let cursor = offset;
    let fresh: AssetCardView[] = [];
    const matches = new Map<string, readonly string[]>();
    try {
      do {
        const result = await loadPage({ ...conditions, offset: cursor, limit: PAGE_SIZE });
        if (!valid()) return;
        const { page } = result;
        for (const hit of result.reasons ?? []) matches.set(hit.asset_id, hit.reasons);
        fresh = fresh.concat(page.items);
        total = page.total;
        cursor += page.items.length;
        if (!page.items.length) break;
      } while (cursor < total && cursor < until);
      nextOffset.current = cursor;
      totalRef.current = total;
      setTotal(total);
      setCompleted({ generation: gen, revision: searchRevision, conditions });
      if (offset === 0) setReasons(matches.size ? matches : NO_REASONS);
      else if (matches.size) setReasons((previous) => new Map([...previous, ...matches]));
      setItems((previous) => {
        const base = offset === 0 ? [] : previous;
        const seen = new Set(base.map((card) => card.asset_id));
        const next = fresh.filter((card) => {
          if (seen.has(card.asset_id)) return false;
          seen.add(card.asset_id);
          return true;
        });
        return base.concat(next.map((card) => {
          const patch = patches.get(card.asset_id);
          return patch ? { ...card, ...patch } : card;
        }));
      });
    } catch (e) {
      if (valid()) setError(errorText(e));
    } finally {
      if (valid()) {
        busy.current = false;
        setLoading(false);
      }
    }
  }, [enabled, loadPage, readScope, scopeEpoch, searchRevision, readSearchRevision]);

  useLayoutEffect(() => {
    query.current = filters;
    const gen = ++generation.current;
    cancelHover();
    nextOffset.current = 0;
    totalRef.current = null;
    setItems([]);
    setReasons(NO_REASONS);
    setTotal(null);
    setEpoch(gen);
    setDisplayEpoch(scopeEpoch);
    busy.current = false;
    setLoading(false);
    setError(null);
    void fetchPages(0, PAGE_SIZE, gen);
    return () => { generation.current += 1; };
  }, [filters, reloadToken, scopeEpoch, fetchPages]);

  const loadMore = useCallback(() => {
    const offset = nextOffset.current;
    if (busy.current || totalRef.current === null || offset >= totalRef.current) return;
    void fetchPages(offset, offset + PAGE_SIZE, generation.current);
  }, [fetchPages]);

  const collectIds = useCallback((active: () => boolean) => {
    const gen = generation.current;
    const conditions = query.current;
    const valid = () => enabled && active() && gen === generation.current && isCurrentScope(readScope, scopeEpoch)
      && (readSearchRevision?.() ?? searchRevision) === searchRevision;
    return collectSelectionIds(async (offset) => {
      const { page } = await loadPage({ ...conditions, offset, limit: PAGE_SIZE });
      return { ids: page.items.map((card) => card.asset_id), total: page.total };
    }, valid);
  }, [enabled, loadPage, readScope, scopeEpoch, searchRevision, readSearchRevision]);

  const patch = useCallback((ids: readonly string[], change: MetadataPatch) => {
    if (!isCurrentScope(readScope, scopeEpoch)) return;
    const keys = new Set(ids);
    if (busy.current) {
      const patches = pendingPatches.current;
      for (const id of keys) patches.set(id, { ...patches.get(id), ...change });
    }
    setItems((list) => list.map((card) => keys.has(card.asset_id) ? { ...card, ...change } : card));
  }, [readScope, scopeEpoch]);

  // Keep the loaded depth and the grid epoch for edits that change filter membership.
  const reconcile = useCallback(() => {
    if (!isCurrentScope(readScope, scopeEpoch)) return;
    void fetchPages(0, Math.max(PAGE_SIZE, nextOffset.current), ++generation.current);
  }, [fetchPages, readScope, scopeEpoch]);

  if (displayEpoch !== scopeEpoch) {
    return { items: [], reasons: NO_REASONS, total: null, loading: enabled, error: null, hasMore: false, currentResult: false, epoch, loadMore, collectIds, patch, reconcile };
  }
  const hasMore = error === null && total !== null && nextOffset.current < total;
  const currentResult = completed?.generation === generation.current && completed.revision === searchRevision
    && completed.conditions === filters;
  return { items, reasons, total, loading, error, hasMore, currentResult, epoch, loadMore, collectIds, patch, reconcile };
}
