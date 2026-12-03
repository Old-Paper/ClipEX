// 职责：将原生拖放与文件选择统一为前台登记流程。
// 输入：导入目标、Rust 导入回执、素材库操作锁与安静刷新动作。
// 输出：两种导入入口；不更改当前搜索、标签页或目录。
import { importDroppedPaths, importPickedFiles } from "../api/ipc";
import { consumeImportReceipt } from "../lib/importFeedback";
import { notify } from "../lib/notice";
import type { ImportDropResult } from "../types/generated/ImportDropResult";
import type { RootInfo } from "../types/generated/RootInfo";
import type { ScopeReader } from "../lib/workspaceTabs";

interface ImportActions {
  folderRelPath: string | null;
  readScope: ScopeReader;
  readRoots: () => RootInfo[];
  changeRoots: (label: string, action: () => Promise<void>) => Promise<void>;
  refreshRoots: () => Promise<void>;
  refreshIndexed: () => void;
}

export function useFileImport(actions: ImportActions) {
  const { folderRelPath, readScope, readRoots, changeRoots, refreshRoots, refreshIndexed } = actions;
  function finishImport(result: ImportDropResult | null) {
    consumeImportReceipt(result, { refreshIndexed, notify,
      refreshRoots: () => { void refreshRoots().catch(() => notify("读取新增挂载目录失败，请刷新后重试。", "error")); },
    });
  }

  function importDrop(paths: string[], target: { absolutePath: string } | null) {
    return changeRoots("导入", async () => finishImport(await importDroppedPaths(paths, target?.absolutePath ?? null)));
  }

  function importFiles() {
    const { activeRootId, crossSearch } = readScope();
    const root = readRoots().find((item) => item.root_id === activeRootId);
    if (!root || crossSearch) {
      notify("请先打开一个素材库的目标文件夹，再选择要导入的文件。", "error");
      return;
    }
    const targetDir = folderRelPath
      ? `${root.display_path.replace(/[\\/]+$/, "")}\\${folderRelPath.replaceAll("/", "\\")}`
      : root.display_path;
    return changeRoots("导入", async () => finishImport(await importPickedFiles(targetDir)));
  }

  return { importDrop, importFiles };
}
