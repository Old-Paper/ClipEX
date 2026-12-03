// 职责：协调文件夹和回收站操作、路径选区、索引查询与反馈。
// 输入：当前库、用户选中的目录或素材 ID、受限 IPC 的结果。
// 输出：侧栏操作与回收站动作；磁盘变更后刷新查询并保留可用选区。
import { useRef } from "react";
import {
  clearTrash, listFolders, createFolder, deleteTrash, moveFolder, renameFolder, reorderFolder,
  restoreTrash, revealFolder, trashAssets, trashFolder,
} from "../api/ipc";
import type { FolderActions, FolderLocation } from "../lib/folderSidebar";
import { notify } from "../lib/notice";
import { confirmTrashAction } from "../lib/trashPrompt";
import { isCurrentScope } from "../lib/workspaceTabs";
import { cancelHover } from "../preview/engine";
import type { FolderMutationResult } from "../types/generated/FolderMutationResult";
import type { TrashEntry } from "../types/generated/TrashEntry";
import type { TrashMutationResult } from "../types/generated/TrashMutationResult";
import type { Library } from "./useLibrary";

function suffix(lib: Library, source: FolderLocation): string | null {
  const path = source.folderPath;
  if (!path || lib.rootId !== source.rootId) return null;
  if (lib.folderRelPath === path) return "";
  return lib.folderRelPath?.startsWith(`${path}/`) ? lib.folderRelPath.slice(path.length) : null;
}

export function useFolderActions(lib: Library) {
  const current = useRef(lib);
  current.current = lib;
  const writing = useRef(false);

  async function write<T>(call: () => Promise<T>, disk = true): Promise<T> {
    if (writing.current || (disk && (current.current.scanning || current.current.backfillingColors || current.current.changingRoots))) {
      throw new Error("正在处理其他素材操作，请稍后重试。");
    }
    writing.current = true;
    if (disk) cancelHover();
    try {
      return await call();
    } finally {
      writing.current = false;
    }
  }

  function retarget(source: FolderLocation, relPath: string) {
    const selected = suffix(current.current, source);
    if (selected !== null) current.current.selectFolder(source.rootId, relPath + selected);
  }

  function relocate(source: FolderLocation, run: () => Promise<FolderMutationResult>) {
    return write(async () => {
      const { readScope, scopeEpoch } = current.current;
      const result = await run();
      if (isCurrentScope(readScope, scopeEpoch)) retarget(source, result.rel_path);
      await current.current.refreshLibrary();
      if (result.warning) notify(result.warning, "error");
    });
  }

  function report(result: TrashMutationResult, success: string) {
    const warnings = result.warnings;
    if (warnings.length) {
      notify(`已处理 ${result.affected} 项；${warnings[0]}${warnings.length > 1 ? `（共 ${warnings.length} 条提示）` : ""}`, "error");
    } else if (result.affected) {
      notify(success);
    }
  }

  const folderActions: FolderActions = {
    create: (parent, name) => write(async () => {
      const result = await createFolder(parent.rootId, parent.folderPath ?? "", name);
      await current.current.refreshFolders();
      if (result.warning) notify(result.warning, "error");
    }),
    rename: (source, name) => relocate(source, () => renameFolder(source.rootId, source.folderPath ?? "", name)),
    move: (source, target) => relocate(source, () => {
      if (source.rootId !== target.rootId) throw new Error("只能在同一挂载根内移动文件夹。");
      return moveFolder(source.rootId, source.folderPath ?? "", target.folderPath ?? "");
    }),
    reorder: (source, target, edge) => write(async () => {
      if (source.rootId !== target.rootId) throw new Error("只能调整同一挂载根的同级文件夹顺序。");
      await reorderFolder(source.rootId, source.folderPath ?? "", target.folderPath ?? "", edge === "after");
      await current.current.refreshFolders();
    }, false),
    reveal: (source) => revealFolder(source.rootId, source.folderPath ?? ""),
    trash: (source) => write(async () => {
      const { readScope, scopeEpoch } = current.current;
      const folders = await listFolders(source.rootId);
      const folder = folders.find((row) => row.rel_dir === source.folderPath);
      if (!folder) throw new Error("文件夹不存在。");
      if (!isCurrentScope(readScope, scopeEpoch)
        || !await confirmTrashAction(`将文件夹「${folder.name}」移入回收站？将影响 ${folder.total_count} 项素材。`)) return;
      const result = await trashFolder(source.rootId, source.folderPath ?? "");
      if (isCurrentScope(readScope, scopeEpoch) && result.affected && source.folderPath && suffix(current.current, source) !== null) {
        const slash = source.folderPath.lastIndexOf("/");
        current.current.selectFolder(source.rootId, slash < 0 ? null : source.folderPath.slice(0, slash));
      }
      await current.current.refreshLibrary();
      report(result, "文件夹已移入回收站");
    }),
  };

  return {
    folderActions,
    trashAssets: (assetIds: readonly string[]) => write(async () => {
      const result = await trashAssets(assetIds);
      await current.current.refreshLibrary();
      report(result, `已将 ${result.affected} 项素材移入回收站`);
    }),
    restore: (entry: TrashEntry) => write(async () => {
      const result = await restoreTrash(entry.root_id, entry.trash_id);
      await current.current.refreshLibrary();
      if (result.warning) notify(result.warning, "error");
      else notify(`已还原到：${result.rel_path}`);
    }),
    purge: (entry: TrashEntry) => write(async () => report(await deleteTrash(entry.root_id, entry.trash_id, true), "已彻底删除")),
    clear: () => write(async () => report(await clearTrash(true), "已清空回收站")),
  };
}
