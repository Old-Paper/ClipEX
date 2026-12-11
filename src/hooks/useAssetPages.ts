// 职责：按组合筛选拉取及续载素材卡片，并就地同步元数据编辑。
// 输入：生成查询的筛选字段、扫描版本和带素材 ID 的编辑回执。
// 输出：分页状态、筛选 epoch、续载与保留滚动位置的重校验动作。
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { errorText, listAssetCards } from "../api/ipc";
import { PAGE_SIZE } from "../lib/media";
import { applyCardPatches, mergeCardPatches, planMediaUpdates, type CardPatch } from "../lib/mediaMetadataUpdates";
import { collectSelectionIds } from "../lib/selection";
import { isSearchTicketCurrent } from "../lib/searchMode";
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import { cancelHover } from "../preview/engine";
import type { AiSearchHit } from "../types/generated/AiSearchHit";
import type { AssetCardPage } from "../types/generated/AssetCardPage";
import type { AssetCardQuery } from "../types/generated/AssetCardQuery";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { MediaMetadataUpdate } from "../types/generated/MediaMetadataUpdate";
import { useMediaMetadataUpdates } from "./useMediaMetadataUpdates";

export type CardFilters = Omit<AssetCardQuery, "offset" | "limit">;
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
  collectIds: (active: () => boolean, observe?: (card: AssetCardView) => void) => Promise<Set<string> | null>;
  patch: (ids: readonly string[], patch: CardPatch) => void;
  reconcile: () => void;
}

export function useAssetPages(
  filters: CardFilters, reloadToken: number, scopeEpoch: number, readScope: ScopeReader, enabled: boolean,
  loadPage: CardPageLoader = loadCards, searchRevision = 0, readSearchRevision?: () => number,
  quietRevision = 0,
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
  const loaded = useRef<AssetCardView[]>([]);
  const reconcileQueued = useRef(false);
  // Only patches newer than a page request can override that request. Keep no long-lived cache.
  const pendingPatches = useRef<Map<string, CardPatch> | null>(null);
  const currentQuery = useCallback(() => enabled && isCurrentScope(readScope, scopeEpoch)
    && isSearchTicketCurrent({ revision: searchRevision, scopeEpoch },
      { revision: readSearchRevision?.() ?? searchRevision, scopeEpoch }),
  [enabled, readScope, scopeEpoch, searchRevision, readSearchRevision]);

  const fetchPages = useCallback(async function fetch(offset: number, until: number, gen: number, quiet = false) {
    const valid = () => gen === generation.current && currentQuery();
    if (!valid()) return;
    busy.current = true;
    if (!quiet) {
      setLoading(true);
      setError(null);
    }
    const conditions = query.current;
    const patches = new Map<string, CardPatch>();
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
      const base = offset === 0 ? [] : loaded.current;
      const seen = new Set(base.map((card) => card.asset_id));
      const next = fresh.filter((card) => {
        if (seen.has(card.asset_id)) return false;
        seen.add(card.asset_id);
        return true;
      });
      loaded.current = base.concat(applyCardPatches(next, patches));
      setItems(loaded.current);
      if (quiet) setError(null);
    } catch (e) {
      if (valid() && !quiet) setError(errorText(e));
    } finally {
      if (valid()) {
        busy.current = false;
        pendingPatches.current = null;
        if (!quiet) setLoading(false);
        if (reconcileQueued.current) {
          reconcileQueued.current = false;
          void fetch(0, Math.max(PAGE_SIZE, nextOffset.current), gen, true);
        }
      }
    }
  }, [currentQuery, loadPage, searchRevision]);

  useLayoutEffect(() => {
    query.current = filters;
    const gen = ++generation.current;
    cancelHover();
    nextOffset.current = 0;
    totalRef.current = null;
    loaded.current = [];
    pendingPatches.current = null;
    reconcileQueued.current = false;
    setItems(loaded.current);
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

  const collectIds = useCallback((active: () => boolean, observe?: (card: AssetCardView) => void) => {
    const gen = generation.current;
    const conditions = query.current;
    const valid = () => enabled && active() && gen === generation.current && isCurrentScope(readScope, scopeEpoch)
      && (readSearchRevision?.() ?? searchRevision) === searchRevision;
    return collectSelectionIds(async (offset) => {
      const { page } = await loadPage({ ...conditions, offset, limit: PAGE_SIZE });
      if (observe && valid()) page.items.forEach(observe);
      return { ids: page.items.map((card) => card.asset_id), total: page.total };
    }, valid);
  }, [enabled, loadPage, readScope, scopeEpoch, searchRevision, readSearchRevision]);

  const applyPatches = useCallback((changes: ReadonlyMap<string, CardPatch>) => {
    if (pendingPatches.current) mergeCardPatches(pendingPatches.current, changes);
    const next = applyCardPatches(loaded.current, changes);
    if (next === loaded.current) return;
    loaded.current = next;
    setItems(next);
  }, []);

  const patch = useCallback((ids: readonly string[], change: CardPatch) => {
    if (currentQuery()) applyPatches(new Map(ids.map((id) => [id, change])));
  }, [applyPatches, currentQuery]);

  // Keep loaded depth and the visible grid epoch. Queue one replay behind an in-flight page.
  const reconcile = useCallback(() => {
    if (!currentQuery()) return;
    if (busy.current) reconcileQueued.current = true;
    else void fetchPages(0, Math.max(PAGE_SIZE, nextOffset.current), generation.current, true);
  }, [currentQuery, fetchPages]);

  const appliedQuietRevision = useRef(quietRevision);
  useLayoutEffect(() => {
    if (quietRevision === appliedQuietRevision.current) return;
    appliedQuietRevision.current = quietRevision;
    reconcile();
  }, [quietRevision, reconcile]);

  const receiveMediaUpdates = useCallback((updates: MediaMetadataUpdate[]) => {
    if (!currentQuery()) return;
    const ids = new Set(loaded.current.map((card) => card.asset_id));
    const { patches, reconcile: missing } = planMediaUpdates(query.current, ids, updates);
    if (patches.size) applyPatches(patches);
    if (missing) reconcile();
  }, [applyPatches, currentQuery, reconcile]);
  useMediaMetadataUpdates(enabled, receiveMediaUpdates);

  if (displayEpoch !== scopeEpoch) {
    return { items: [], reasons: NO_REASONS, total: null, loading: enabled, error: null, hasMore: false, currentResult: false, epoch, loadMore, collectIds, patch, reconcile };
  }
  const hasMore = error === null && total !== null && nextOffset.current < total;
  const currentResult = completed?.generation === generation.current && completed.revision === searchRevision
    && completed.conditions === filters;
  return { items, reasons, total, loading, error, hasMore, currentResult, epoch, loadMore, collectIds, patch, reconcile };
}
