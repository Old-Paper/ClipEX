// 职责：隔离 AI 检索路由和一次性扩写的生效条件。
// 输入：作用域、查询文字、筛选快照和 AI 命中数据。
// 输出：无网络副作用的分页路由、过期判断和展示数据。
const EXPANSION_FIELDS = ["categories", "moods", "keywords"];
const termKey = (value) => value.normalize("NFKC").toLowerCase();

function distinctLabels(values) {
  const seen = new Set();
  return values.map((value) => value.trim().replace(/\s+/g, " ")).filter((value) => {
    const key = termKey(value);
    if (!value || seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export function expansionTerms(expansion) {
  return expansion ? distinctLabels(EXPANSION_FIELDS.flatMap((field) => expansion[field])) : [];
}

export function removeExpansionTerm(expansion, term) {
  if (!expansion) return null;
  const key = termKey(term);
  const next = Object.fromEntries(EXPANSION_FIELDS.map((field) => [field,
    distinctLabels(expansion[field]).filter((value) => termKey(value) !== key),
  ]));
  return expansionTerms(next).length ? next : null;
}

export function searchReasonText(reasons) {
  return distinctLabels(reasons ?? []).slice(0, 3).join(" · ");
}

export function usesLocalAi(text, category, mood) {
  return !!(text?.trim() || category || mood);
}

export function semanticSort(query, sortExplicit) {
  return sortExplicit ? query : { ...query, sort_field: null, sort_dir: null };
}

export function makeLocalSearchRequest(query, category, mood, expansion) {
  return { query, category, mood, expansion, mode: "local" };
}

export function makeSemanticSearchRequest(query, category, mood) {
  return { query, category, mood, expansion: null, mode: "semantic" };
}

export function isCurrentSearch(captured, current) {
  return !!current && captured.scopeEpoch === current.scopeEpoch && captured.revision === current.revision && captured.draft === current.draft
    && captured.filterKey === current.filterKey && captured.category === current.category && captured.mood === current.mood;
}

export function canReuseExpansion(search, scopeEpoch, draft) {
  return !!search && search.scopeEpoch === scopeEpoch && search.draft === draft.trim();
}
