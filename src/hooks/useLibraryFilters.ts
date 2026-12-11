// 职责：维护组合筛选、搜索及各自的防抖策略。
// 输入：剪辑筛选、搜索输入、标签和 LAB 色板交互。
// 输出：即时控件状态及用于分页的稳定查询条件。
import { useCallback, useLayoutEffect, useMemo, useState } from "react";
import {
  BROWSE_FILTER_DEBOUNCE_MS, countBrowseFilters, defaultBrowseFilters, serializeBrowseFilters,
  type BrowseFilters,
} from "../lib/browseFilters";
import type { LabColor } from "../types/generated/LabColor";

import { useSearchInput } from "./useSearchInput";

export const DEFAULT_COLOR_TOLERANCE = 25;
const EMPTY_BROWSE_QUERY = JSON.stringify(serializeBrowseFilters(defaultBrowseFilters()));

export function useLibraryFilters() {
  const search = useSearchInput();
  const { searchDraft, searchText, clearSearch } = search;
  const [tagPrefix, setTagPrefix] = useState<string | null>(null);
  const [browse, setBrowse] = useState(defaultBrowseFilters);
  const [browseQuery, setBrowseQuery] = useState(EMPTY_BROWSE_QUERY);
  const [colorLab, setColorLab] = useState<LabColor | null>(null);
  const [colorTolerance, setColorTolerance] = useState(DEFAULT_COLOR_TOLERANCE);
  const serialized = JSON.stringify(serializeBrowseFilters(browse));

  function updateBrowse<K extends keyof BrowseFilters>(field: K, value: BrowseFilters[K]) {
    setBrowse((current) => ({ ...current, [field]: value }));
  }


  useLayoutEffect(() => {
    const timeout = window.setTimeout(() => setBrowseQuery(serialized), BROWSE_FILTER_DEBOUNCE_MS);
    return () => window.clearTimeout(timeout);
  }, [serialized]);

  const settled = useMemo(() => JSON.parse(browseQuery) as ReturnType<typeof serializeBrowseFilters>, [browseQuery]);
  const queryFilters = useMemo(() => ({
    ...settled,
    media_type: null,
    search_text: searchText,
    tag_prefix: tagPrefix,
    color_lab: colorLab,
    color_tolerance: colorLab ? colorTolerance : null,
  }), [settled, searchText, tagPrefix, colorLab, colorTolerance]);


  const clearContentFilters = useCallback(() => {
    clearSearch();
    setTagPrefix(null);
    setBrowse(defaultBrowseFilters());
    setBrowseQuery(EMPTY_BROWSE_QUERY);
    setColorLab(null);
    setColorTolerance(DEFAULT_COLOR_TOLERANCE);
  }, [clearSearch]);

  const browseFilterCount = countBrowseFilters(browse);
  return {
    ...search, tagPrefix, setTagPrefix,
    browse, updateBrowse, browseFilterCount,
    rightsAcrossFolders: !!(settled.rights_badges?.length || settled.copyright_statuses?.length),
    colorLab, setColorLab, colorTolerance, setColorTolerance,
    queryFilters, clearContentFilters,
    hasContentFilters: !!(searchDraft || searchText || tagPrefix || browseFilterCount || colorLab),
  };
}
