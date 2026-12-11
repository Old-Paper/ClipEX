// 职责：定义剪辑筛选草稿、有效查询参数和筛选项计数。
// 输入：生成的查询类型、控件值与时长单位。
// 输出：默认值、可绑定的参数、跨目录信号及校验结果。
import type { AssetCardQuery } from "../types/generated/AssetCardQuery";
import type { CardMediaKind } from "../types/generated/CardMediaKind";
import type { CardRightsFilter } from "../types/generated/CardRightsFilter";
import type { CopyrightStatus } from "../types/generated/CopyrightStatus";
import type { ImportedWithin } from "../types/generated/ImportedWithin";

export type DurationUnit = "seconds" | "minutes";
export type DurationDraft = { min: string; max: string; unit: DurationUnit };
export type BrowseFilters = {
  kinds: CardMediaKind[];
  rights: CardRightsFilter[];
  copyright: (CopyrightStatus | null)[];
  ratings: number[];
  duration: DurationDraft;
  imported: ImportedWithin | null;
  untagged: boolean;
  hasNote: boolean;
};

export const BROWSE_FILTER_DEBOUNCE_MS = 150;

export function defaultBrowseFilters(): BrowseFilters {
  return {
    kinds: [], rights: [], copyright: [], ratings: [], duration: { min: "", max: "", unit: "seconds" },
    imported: null, untagged: false, hasNote: false,
  };
}

export function toggleChoice<T>(choices: readonly T[], value: T, checked: boolean): T[] {
  return checked ? [...new Set([...choices, value])] : choices.filter((choice) => choice !== value);
}

export function durationToSeconds(value: string, unit: DurationUnit): number | null {
  if (!value.trim()) return null;
  const seconds = Number(value) * (unit === "minutes" ? 60 : 1);
  return Number.isFinite(seconds) && seconds >= 0 && seconds <= Number.MAX_SAFE_INTEGER / 1000
    ? Math.round(seconds * 1000) / 1000 : null;
}

export function changeDurationUnit(duration: DurationDraft, unit: DurationUnit): DurationDraft {
  if (unit === duration.unit) return duration;
  const convert = (text: string) => {
    const seconds = durationToSeconds(text, duration.unit);
    return seconds === null ? text : String(unit === "minutes" ? seconds / 60 : seconds);
  };
  return { min: convert(duration.min), max: convert(duration.max), unit };
}

export function durationBounds(duration: DurationDraft) {
  const min = durationToSeconds(duration.min, duration.unit);
  const max = durationToSeconds(duration.max, duration.unit);
  const invalid = (duration.min.trim() !== "" && min === null)
    || (duration.max.trim() !== "" && max === null)
    || (min !== null && max !== null && min > max);
  return { min, max, invalid };
}

type BrowseQuery = Pick<AssetCardQuery, "media_kinds" | "rights_badges" | "copyright_statuses" | "ratings" |
  "duration_min_secs" | "duration_max_secs" | "imported_within" | "untagged" | "has_note">;

export function serializeBrowseFilters(filters: BrowseFilters): BrowseQuery {
  const { min, max, invalid } = durationBounds(filters.duration);
  return {
    media_kinds: filters.kinds.length ? [...filters.kinds].sort() : null,
    rights_badges: filters.rights.length ? [...filters.rights].sort() : null,
    copyright_statuses: filters.copyright.length ? [...filters.copyright].sort() : null,
    ratings: filters.ratings.length ? [...filters.ratings].sort((a, b) => a - b) : null,
    duration_min_secs: invalid ? null : min,
    duration_max_secs: invalid ? null : max,
    imported_within: filters.imported,
    untagged: filters.untagged || null,
    has_note: filters.hasNote || null,
  };
}

export function countBrowseFilters(filters: BrowseFilters): number {
  const query = serializeBrowseFilters(filters);
  return (query.media_kinds?.length ?? 0) + (query.rights_badges?.length ?? 0)
    + (query.ratings?.length ?? 0) + (query.copyright_statuses?.length ?? 0)
    + Number(query.duration_min_secs !== null || query.duration_max_secs !== null)
    + Number(Boolean(query.imported_within)) + Number(Boolean(query.untagged)) + Number(Boolean(query.has_note));
}
