// 职责：由已提交的媒体事件生成卡片补丁，并判断是否需要重读当前查询。
// 输入：生成的媒体事件、卡片查询范围和已加载素材 ID。
// 输出：按 ID 合并的字段补丁及一次安静重读的标记。
import type { AssetCardQuery } from "../types/generated/AssetCardQuery";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { MediaMetadataUpdate } from "../types/generated/MediaMetadataUpdate";

export type CardPatch = Partial<Pick<AssetCardView, "has_note" | "rating" | "file_name" | "media_type"
  | "duration_ms" | "width" | "height" | "thumb_status" | "thumb_rel_path" | "copyright_status">>;

const pathParts = (path: string) => path.toLowerCase().split(/[\\/]+/).filter(Boolean);

function inPathScope(query: Pick<AssetCardQuery, "root_id" | "folder_rel_path" | "include_subfolders">,
  update: MediaMetadataUpdate) {
  if (query.root_id === null) return true;
  if (query.root_id !== update.root_id) return false;
  const folder = pathParts(query.folder_rel_path ?? "");
  const parent = pathParts(update.rel_path).slice(0, -1);
  return (query.include_subfolders !== false || parent.length === folder.length)
    && folder.every((part, i) => parent[i] === part);
}

export function planMediaUpdates(query: AssetCardQuery | Omit<AssetCardQuery, "offset" | "limit">,
  loadedIds: ReadonlySet<string>, updates: readonly MediaMetadataUpdate[]) {
  const patches = new Map<string, CardPatch>();
  let reconcile = false;
  for (const update of updates) {
    if (!inPathScope(query, update)) continue;
    const { asset_id, media_type, duration_ms, width, height, thumb_status, thumb_rel_path } = update;
    patches.set(asset_id, { media_type, duration_ms, width, height, thumb_status, thumb_rel_path });
    // The database owns membership (including other filters and pagination).
    // Only insertions or metadata-sensitive membership/order can affect ordinary unloaded pages.
    reconcile ||= update.replaced_asset_id != null || (!loadedIds.has(asset_id) && update.inserted)
      || query.media_type !== null || !!query.media_kinds?.length || !!query.copyright_statuses?.length || query.color_lab != null
      || query.sort_field === "kind" || query.sort_field === "duration"
      || query.duration_min_secs != null || query.duration_max_secs != null;
  }
  return { patches, reconcile };
}

export function mergeCardPatches(target: Map<string, CardPatch>, changes: ReadonlyMap<string, CardPatch>) {
  for (const [id, patch] of changes) target.set(id, { ...target.get(id), ...patch });
}

export function applyCardPatches(cards: AssetCardView[], patches: ReadonlyMap<string, CardPatch>) {
  let changed = false;
  const next = cards.map((card) => {
    const patch = patches.get(card.asset_id);
    if (!patch || Object.keys(patch).every((key) => card[key as keyof CardPatch] === patch[key as keyof CardPatch])) return card;
    changed = true;
    return { ...card, ...patch };
  });
  return changed ? next : cards;
}
