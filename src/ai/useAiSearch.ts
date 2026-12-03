// 职责：协调本地分页、范围内筛选统计与显式一次性 AI 扩写。
// 输入：素材查询、库范围、共享 AI 状态与用户动作。
// 输出：分页结果、命中理由、筛选项和扩写状态；不保存原始查询或扩写。
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { isSearchTicketCurrent, searchMode, showAiHandoff } from "../lib/searchMode";
import { PAGE_SIZE } from "../lib/media";
import { useAssetPages, type CardFilters, type CardPageLoader } from "../hooks/useAssetPages";
import type { Library } from "../hooks/useLibrary";
import type { AiExpansion } from "../types/generated/AiExpansion";
import type { AiFacets } from "../types/generated/AiFacets";
import { aiListFacets, aiSearchAssets } from "./ipc";
import { useAiRuntime } from "./runtime";
import {
  canReuseExpansion, isCurrentSearch, makeLocalSearchRequest, makeSemanticSearchRequest, removeExpansionTerm, semanticSort, usesLocalAi,
} from "./searchRules.mjs";

interface FacetSelection {
  scopeEpoch: number;
  category: string | null;
  mood: string | null;
}

interface SearchSnapshot extends FacetSelection {
  revision: number;
  draft: string;
  filters: CardFilters;
  filterKey: string;
}

interface SearchOutcome extends SearchSnapshot {
  expansion: AiExpansion | null;
  degraded: boolean;
}

export function useAiSearch(lib: Library, filters: CardFilters, visible: boolean, sortExplicit: boolean) {
  const { rootId, readScope, scopeEpoch, searchDraft, reloadToken, portalBrowseRevision,
    searchRevision, readSearchRevision, searchSettled, runLocalSearch } = lib;
  const browseRevision = portalBrowseRevision + lib.indexRevision;
  const { config, indexRevision } = useAiRuntime();
  const [selection, setSelection] = useState<FacetSelection | null>(null);
  const category = selection?.scopeEpoch === scopeEpoch ? selection.category : null;
  const mood = selection?.scopeEpoch === scopeEpoch ? selection.mood : null;
  const [facetResult, setFacetResult] = useState<{ scopeEpoch: number; value: AiFacets | null } | null>(null);
  const facets = facetResult?.scopeEpoch === scopeEpoch ? facetResult.value : null;
  const facetsFailed = facetResult?.scopeEpoch === scopeEpoch && facets === null;
  const [outcome, setOutcome] = useState<SearchOutcome | null>(null);
  const [pending, setPending] = useState<SearchSnapshot | null>(null);
  const inFlight = useRef<SearchSnapshot | null>(null);
  const discarded = useRef(0);
  const current = useRef<SearchSnapshot | null>(null);
  const draft = searchDraft.trim();
  const semanticAvailable = visible && rootId !== null;
  const semanticEnabled = semanticAvailable && config?.enabled === true && !!config.base_url.trim() && !!config.model_id.trim()
    && (config.provider_kind === "local" || config.has_api_key);

  useLayoutEffect(() => {
    // The stored draft already replaces debounced search_text on an explicit click.
    const filterKey = JSON.stringify({ ...filters, search_text: null });
    const snapshot = { draft, revision: searchRevision, scopeEpoch, filters, filterKey, category, mood };
    if (!semanticEnabled) current.current = null;
    else if (!isCurrentSearch(snapshot, current.current)) current.current = snapshot;
  }, [draft, searchRevision, scopeEpoch, filters, category, mood, semanticEnabled]);

  useLayoutEffect(() => () => { current.current = null; }, []);

  useLayoutEffect(() => {
    // Clearing, editing, changing scopes or opting out discards in-memory expansions.
    setOutcome(null);
  }, [searchRevision, scopeEpoch, semanticEnabled]);

  useEffect(() => {
    if (rootId === null || !visible) return;
    let live = true;
    const update = (value: AiFacets | null) => {
      if (live && readScope().scopeEpoch === scopeEpoch) setFacetResult({ scopeEpoch, value });
    };
    void aiListFacets(filters.root_id).then(update, () => update(null));
    return () => { live = false; };
  }, [rootId, filters.root_id, visible, scopeEpoch, readScope, reloadToken, browseRevision, indexRevision]);

  const ticket = { revision: searchRevision, scopeEpoch };
  const usableOutcome = semanticEnabled && outcome && isSearchTicketCurrent(outcome, ticket) ? outcome : null;
  const mode = searchMode(draft, !!usableOutcome && !usableOutcome.degraded);
  const activeSemantic = mode === "ai";
  const effectiveText = activeSemantic ? draft : filters.search_text;
  const effectiveFilters = useMemo(() => ({ ...filters, search_text: effectiveText }), [filters, effectiveText]);
  const expansion = activeSemantic ? usableOutcome?.expansion ?? null : null;
  const useSemanticRanking = activeSemantic && !sortExplicit;
  const loadPage = useCallback<CardPageLoader>((query) => (
    aiSearchAssets(makeLocalSearchRequest(semanticSort(query, !useSemanticRanking), category, mood, expansion))
  ), [category, mood, expansion, useSemanticRanking]);
  const local = usesLocalAi(effectiveText, category, mood);
  const pages = useAssetPages(effectiveFilters, local ? reloadToken + indexRevision : reloadToken, scopeEpoch, readScope,
    visible && rootId !== null && (searchSettled || activeSemantic), local ? loadPage : undefined,
    searchRevision, readSearchRevision, browseRevision);
  const currentPending = pending !== null && isSearchTicketCurrent(pending, ticket);

  async function runSemantic() {
    const snapshot = current.current;
    if (!snapshot?.draft || inFlight.current === snapshot || readScope().scopeEpoch !== snapshot.scopeEpoch
      || readSearchRevision() !== snapshot.revision) return;
    inFlight.current = snapshot;
    setPending(snapshot);
    const revision = discarded.current;
    const valid = () => isSearchTicketCurrent(snapshot, { revision: readSearchRevision(), scopeEpoch: readScope().scopeEpoch })
      && current.current === snapshot && discarded.current === revision;
    try {
      const query = { ...snapshot.filters, search_text: snapshot.draft, offset: 0, limit: PAGE_SIZE };
      const result = await aiSearchAssets(makeSemanticSearchRequest(semanticSort(query, sortExplicit), snapshot.category, snapshot.mood));
      if (valid()) setOutcome({ ...snapshot, expansion: result.expansion, degraded: result.degraded });
    } catch {
      // Keep the original offline query available even if the semantic IPC itself fails.
      if (valid()) setOutcome({ ...snapshot, expansion: null, degraded: true });
    } finally {
      if (inFlight.current === snapshot) inFlight.current = null;
      setPending((value) => value === snapshot ? null : value);
    }
  }

  return {
    pages, facets, facetsFailed, category, mood,
    setCategory: (value: string | null) => setSelection({ scopeEpoch, category: value, mood }),
    setMood: (value: string | null) => setSelection({ scopeEpoch, category, mood: value }),
    clearFacets: () => setSelection(null),
    semantic: {
      available: semanticAvailable, enabled: semanticEnabled, draft, currentPending, mode,
      handoff: !currentPending && showAiHandoff(mode, pages.total, pages.loading, pages.error, searchSettled, pages.currentResult),
      outcome: usableOutcome,
      clearExpansion: () => { discarded.current += 1; setOutcome(null); runLocalSearch(); },
      removeTerm: (term: string) => setOutcome((previous) => {
        if (!previous || !canReuseExpansion(previous, scopeEpoch, draft)) return previous;
        return { ...previous, expansion: removeExpansionTerm(previous.expansion, term) };
      }),
      run: runSemantic,
    },
  };
}

export type AiSearch = ReturnType<typeof useAiSearch>;
