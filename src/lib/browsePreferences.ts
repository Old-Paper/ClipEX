// 职责：统一浏览排序、布局和卡片显示的本地偏好契约。
// 输入：生成的排序类型以及可选的 Storage 读写器。
// 输出：容错默认值、中文标签和持久化函数。
import type { AssetSortDir } from "../types/generated/AssetSortDir";
import type { AssetSortField } from "../types/generated/AssetSortField";

export const SORT_LABELS = {
  imported_at: "导入时间",
  created_at: "创建时间",
  modified_at: "修改时间",
  name: "名称",
  kind: "类型",
  rights_status: "版权状态",
  size: "文件大小",
  rating: "评分",
  duration: "时长",
} satisfies Record<AssetSortField, string>;

export type BrowseSort = { field: AssetSortField; dir: AssetSortDir };
export type BrowseLayout = "grid" | "list";
export type CardVisibility = { name: boolean; kind: boolean; secondary: boolean };
export type BrowsePreferences = { sort: BrowseSort; sortExplicit?: boolean; layout: BrowseLayout; card: CardVisibility };

export const BROWSE_PREFERENCES_KEY = "clipex.browse-preferences";
export const DEFAULT_BROWSE_PREFERENCES: BrowsePreferences = {
  sort: { field: "imported_at", dir: "desc" },
  layout: "grid",
  card: { name: true, kind: true, secondary: true },
};

function object(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === "object" ? value as Record<string, unknown> : {};
}

export function readBrowsePreferences(storage?: Pick<Storage, "getItem">): BrowsePreferences {
  const defaults = DEFAULT_BROWSE_PREFERENCES;
  try {
    const prefs = object(JSON.parse(storage?.getItem(BROWSE_PREFERENCES_KEY) ?? "null"));
    const sort = object(prefs.sort);
    const card = object(prefs.card);
    return {
      sort: {
        field: typeof sort.field === "string" && Object.prototype.hasOwnProperty.call(SORT_LABELS, sort.field)
          ? sort.field as AssetSortField : defaults.sort.field,
        dir: sort.dir === "asc" || sort.dir === "desc" ? sort.dir : defaults.sort.dir,
      },
      ...(prefs.sortExplicit === true ? { sortExplicit: true } : {}),
      layout: prefs.layout === "list" ? "list" : defaults.layout,
      card: {
        name: typeof card.name === "boolean" ? card.name : defaults.card.name,
        kind: typeof card.kind === "boolean" ? card.kind : defaults.card.kind,
        secondary: typeof card.secondary === "boolean" ? card.secondary : defaults.card.secondary,
      },
    };
  } catch {
    return defaults;
  }
}

export function formatFileSize(value: string | null | undefined): string {
  if (value == null || !/^\d+$/.test(value)) return "";
  const bytes = Number(value);
  if (!Number.isFinite(bytes)) return "";
  const units = ["字节", "千字节", "兆字节", "吉字节", "太字节", "拍字节"];
  let unit = 0;
  let amount = bytes;
  while (amount >= 1024 && unit < units.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return `${amount.toLocaleString("zh-CN", { maximumFractionDigits: unit === 0 ? 0 : 1 })} ${units[unit]}`;
}

export function writeBrowsePreferences(storage: Pick<Storage, "setItem"> | undefined, prefs: BrowsePreferences) {
  try { storage?.setItem(BROWSE_PREFERENCES_KEY, JSON.stringify(prefs)); }
  catch { /* The session still keeps the in-memory preferences. */ }
}
