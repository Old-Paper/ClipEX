// 职责：展示按操作分组的素材菜单、评分和移动目标列表。
// 输入：右键坐标、选区、当前库、已配置的识别服务与编辑回调。
// 输出：针对整个选区执行操作，重命名限单项，回收须确认。
import { useState } from "react";
import { openAssetExternal, revealAsset, errorText } from "../api/ipc";
import { recognizeAssetAi } from "../ai/ipc";
import { useAiRuntime, runAiQueueCommand } from "../ai/runtime";
import type { Library } from "../hooks/useLibrary";
import { confirmTrash } from "../lib/hotkeyMap";
import { moveWithHistory } from "../lib/moveHistory";
import { notify } from "../lib/notice";
import { confirmTrashAction } from "../lib/trashPrompt";
import { hasCopiedTags, selectionClipboard } from "../lib/selectionClipboard";
import type { AssetCardView } from "../types/generated/AssetCardView";
import { FolderPopup, type FolderPopupItem } from "./FolderPopup";

export interface MenuTarget { card: AssetCardView; x: number; y: number }
interface Props {
  target: MenuTarget;
  ids: string[];
  lib: Library;
  onClose: () => void;
  onQuickLook: (card: AssetCardView) => void;
  onRename: (card: AssetCardView) => void;
  onRate: (ids: readonly string[], rating: number) => Promise<void>;
  onTag: () => void;
  onTrash: (ids: string[]) => Promise<unknown>;
  refresh: () => void;
}

export function CardMenu({ target, ids, lib, onClose, onQuickLook, onRename, onRate, onTag, onTrash, refresh }: Props) {
  const [view, setView] = useState<"main" | "rating" | "move">("main");
  const { config, working } = useAiRuntime();
  const { card, x, y } = target;
  const { history, rootId } = lib;
  const scope = history.at();
  const suffix = ids.length > 1 ? `（${ids.length} 项）` : "";
  function run(operation: Promise<unknown>) {
    void operation.catch((error) => notify(`操作未全部完成：${errorText(error)}`, "error"));
  }
  async function each(action: (id: string) => Promise<unknown>) {
    let failures = 0;
    for (const id of ids) {
      if (scope !== history.at()) break;
      try { await action(id); } catch { failures++; }
    }
    if (failures) throw new Error(`${failures} 项失败`);
  }
  const copy = (action: Parameters<typeof selectionClipboard>[0]) => run(selectionClipboard(action, ids, history, refresh));
  const submenu = (next: typeof view) => ({ keepOpen: true, run: () => setView(next) });
  const back = { label: "返回", ...submenu("main") };
  const items: FolderPopupItem[] = [
    { label: "预览", run: () => onQuickLook(card) },
    { label: "文件夹中打开", run: () => run(each(revealAsset)) },
    { label: "用系统默认程序打开", run: () => run(each(openAssetExternal)) },
    { label: "重命名（F2）", groupStart: true, disabled: ids.length !== 1 || !card.file_name, run: () => onRename(card) },
    { label: `复制文件${suffix}`, run: () => copy("files") },
    { label: `复制路径${suffix}`, run: () => copy("path") },
    { label: `评分 ▸${suffix}`, groupStart: true, ...submenu("rating") },
    { label: `打标签…${suffix}`, run: onTag },
    { label: "复制标签", run: () => copy("copyTags") },
    { label: "粘贴标签", disabled: !hasCopiedTags(), run: () => copy("pasteTags") },
    { label: `移动到…${suffix}`, groupStart: true, disabled: !rootId || lib.crossSearch, ...submenu("move") },
    ...(config?.enabled && config.has_api_key ? [{ label: `AI 识别${suffix}`, disabled: working,
      run: () => run(each((id) => runAiQueueCommand(() => recognizeAssetAi(id, lib.crossSearch ? null : rootId)))) }] : []),
    { label: `移入回收站（${ids.length} 项）`, groupStart: true, danger: true,
      run: () => run(confirmTrash("trash", ids.length, confirmTrashAction, () => onTrash(ids))) },
  ];
  let options = items;
  if (view === "rating") options = [back, ...Array.from({ length: 6 }, (_, rating) => ({
    label: `${rating} 星`, checked: ids.length === 1 && card.rating === rating, run: () => run(onRate(ids, rating)),
  }))];
  if (view === "move" && rootId) {
    const paths = ["", ...lib.folders.filter((folder) => folder.root_id === rootId && folder.rel_dir).map((folder) => folder.rel_dir)];
    options = [back, ...paths.map((path) => ({ label: path || "库根目录", run: () => run(
      moveWithHistory(history, scope, rootId, ids, path, false).then(() => lib.refreshLibrary()),
    ) }))];
  }
  return <FolderPopup key={view} x={x} y={y} label="素材操作" items={options} onClose={onClose} />;
}
