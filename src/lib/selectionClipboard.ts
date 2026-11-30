// 职责：共用素材菜单与快捷键的文件、路径和标签剪贴操作。
// 输入：选区快照、当前历史作用域与刷新回调。
// 输出：系统剪贴板内容、会话标签剪贴板或带历史的标签变更。
import { invoke } from "@tauri-apps/api/core";
import { getAssetDetail, resolveAssetPath } from "../api/ipc";
import type { useUndoRedo } from "../hooks/useUndoRedo";
import { editWithHistory } from "./editHistory";
import { notify } from "./notice";
let tags: string[] = [];
export const hasCopiedTags = () => tags.length > 0;
export async function selectionClipboard(action: "files" | "path" | "copyTags" | "pasteTags", ids: readonly string[],
  history: ReturnType<typeof useUndoRedo>, refresh: () => void) {
  const scope = history.at();
  if (action === "files") return invoke("copy_assets_to_clipboard", { assetIds: ids });
  if (action === "path") {
    const paths = await Promise.all(ids.map(resolveAssetPath));
    if (scope === history.at()) await navigator.clipboard.writeText(paths.map((p) => p.abs_path).join("\r\n"));
  } else if (action === "copyTags") {
    const details = await Promise.all(ids.map(getAssetDetail));
    if (scope !== history.at()) return;
    tags = [...new Set(details.flatMap((detail) => detail.tags))];
    notify(`已复制 ${tags.length} 个标签`, "success", 2000);
  } else if (tags.length) {
    const count = await editWithHistory(history, ids, { field: "tags", add: tags, remove: [] });
    if (count && scope === history.at()) refresh();
  }
}
