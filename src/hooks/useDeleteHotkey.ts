// 职责：将 Delete 分派为当前聚焦子目录或选中素材的回收站操作。
// 输入：当前选择、模态状态及移入回收站异步回调。
// 输出：每次按键至多提交一次；输入、组合键及模态不触发删除。
import { useEffect, useRef } from "react";
import { errorText } from "../api/ipc";
import { getDragOwner } from "../lib/dragLock";
import { composingKey, folderLocation, folderRow, hasBlockingPanel, type FolderLocation } from "../lib/folderSidebar";
import { isTypingTarget } from "../lib/media";
import { notify } from "../lib/notice";
import { getPreview } from "../preview/store";

interface Options {
  blocked: boolean;
  trashOpen: boolean;
  assetIds: readonly string[];
  onTrashFolder: (source: FolderLocation) => Promise<unknown>;
  onTrashAssets: (ids: string[]) => Promise<unknown>;
}

export function useDeleteHotkey(options: Options) {
  const current = useRef(options);
  current.current = options;

  useEffect(() => {
    let pending = false;
    let composing = false;
    const startComposition = () => { composing = true; };
    const endComposition = () => { composing = false; };

    function onKey(event: KeyboardEvent) {
      if (event.key !== "Delete" || event.defaultPrevented || event.repeat || composingKey(event) || composing
        || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      const { blocked, trashOpen, assetIds, onTrashAssets, onTrashFolder } = current.current;
      const focused = document.activeElement;
      if (blocked || trashOpen || getDragOwner() || hasBlockingPanel() || getPreview().mode === "quicklook"
        || isTypingTarget(event.target) || isTypingTarget(focused)
        || document.querySelector('[data-testid="color-filter-popup"]')) return;
      const row = folderRow(focused);
      const folder = folderLocation(row);
      if (folder ? !folder.folderPath : !assetIds.length) return;
      event.preventDefault();
      if (pending) return;
      pending = true;
      void Promise.resolve().then(() => folder ? onTrashFolder(folder) : onTrashAssets([...assetIds])).catch((error: unknown) => {
        notify(`无法移入回收站：${errorText(error)}`, "error");
      }).finally(() => { pending = false; });
    }

    window.addEventListener("compositionstart", startComposition, true);
    window.addEventListener("compositionend", endComposition, true);
    window.addEventListener("blur", endComposition);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("compositionstart", startComposition, true);
      window.removeEventListener("compositionend", endComposition, true);
      window.removeEventListener("blur", endComposition);
      window.removeEventListener("keydown", onKey);
    };
  }, []);
}
