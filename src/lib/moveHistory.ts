// 职责：记录移动事务回执并使用同一安全磁盘服务回放。
// 输入：当前库、素材 IDs、目标目录和未分类限制。
// 输出：变更条数和一条含逐文件原路径的历史记录。
import { invoke } from "@tauri-apps/api/core";
import type { useUndoRedo } from "../hooks/useUndoRedo";
import type { AssetMoveReplay } from "../types/generated/AssetMoveReplay";

export function moveWithHistory(history: ReturnType<typeof useUndoRedo>, scope: number, rootId: string,
  assetIds: string[], targetRelDir: string, inboxOnly: boolean) {
  return history.exclusive(scope, async () => {
    const moves = await invoke<AssetMoveReplay[]>("move_assets_recorded", { rootId, assetIds, targetRelDir, inboxOnly });
    const replay = (reverse: boolean) => invoke("replay_asset_moves", { rootId, moves, reverse });
    if (moves.length) history.record(scope, {
      label: `移动素材（${moves.length} 项）`, undo: () => replay(true), redo: () => replay(false),
    });
    return moves.length;
  });
}
