// 职责：从同一数据库事务获得准确的前后值并记录历史。
// 输入：当前库、素材 ID 和标签或星级编辑。
// 输出：实际修改数量及有冲突检查的撤销/重做操作。
import { invoke } from "@tauri-apps/api/core";
import type { useUndoRedo } from "../hooks/useUndoRedo";
import type { AssetEdit } from "../types/generated/AssetEdit";
import type { AssetEditReceipt } from "../types/generated/AssetEditReceipt";

export function editWithHistory(history: ReturnType<typeof useUndoRedo>, ids: readonly string[], change: AssetEdit) {
  const scope = history.at();
  return history.exclusive(scope, async () => {
    const assetIds = [...new Set(ids)];
    if (!assetIds.length) return 0;
    const receipts = await invoke<AssetEditReceipt[]>("edit_assets_recorded", { assetIds, change });
    const replay = (reverse: boolean) => invoke("replay_asset_edits", { receipts, reverse });
    if (receipts.length) history.record(scope, {
      label: `${change.field === "rating" ? "星级" : "标签"}（${receipts.length} 项）`,
      undo: () => replay(true), redo: () => replay(false),
    });
    return receipts.length;
  });
}
