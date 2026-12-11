// 职责：调度统一素材快捷键，保护文本焦点与浮层。
// 输入：当前素材视图、选择、作用域与操作回调。
// 输出：键盘效果与 QuickLook 的前后导航。
import { useCallback, useEffect, useRef } from "react";
import { revealAsset } from "../api/ipc";
import { getDragOwner } from "../lib/dragLock";
import { selectionClipboard } from "../lib/selectionClipboard";
import { folderLocation, folderRow, hasBlockingPanel } from "../lib/folderSidebar";
import { confirmTrash, gridTarget, hotkey } from "../lib/hotkeyMap";
import { hasTypingFocus, watchHotkeyComposition } from "../lib/hotkeyProtection";
import { notify } from "../lib/notice";
import { confirmTrashAction } from "../lib/trashPrompt";
import { closeQuickLook, openQuickLook } from "../preview/engine";
import { getPreview } from "../preview/store";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { FolderLocation } from "../lib/folderSidebar";
import type { useUndoRedo } from "./useUndoRedo";

interface Options {
  items: AssetCardView[];
  navigateSelected: (delta: number) => boolean;
  selectedId: string | null;
  ids: readonly string[];
  lane: "browse" | "inbox";
  select: (id: string) => void;
  extend: (card: AssetCardView) => void;
  scrollTo: (id: string) => void;
  rate: (rating: number) => boolean;
  focusNote: () => boolean;
  focusTag: () => boolean;
  cancelMulti: () => boolean;
  menuOpen: boolean;
  selectAll: () => Promise<void>;
  rename: () => boolean;
  parent: () => void;
  refresh: () => void;
  trashAssets: (ids: string[]) => Promise<unknown>;
  trashFolder: (folder: FolderLocation) => Promise<unknown>;
  history: ReturnType<typeof useUndoRedo>;
}

export function useHotkeys(options: Options): (delta: number) => void {
  const current = useRef(options);
  current.current = options;
  const navigate = useCallback((delta: number) => {
    if (current.current.navigateSelected(delta)) return;
    const { items, selectedId, select, scrollTo } = current.current;
    const index = items.findIndex((c) => c.asset_id === selectedId);
    const next = items[index < 0 ? 0 : index + delta];
    if (!next) return;
    select(next.asset_id);
    scrollTo(next.asset_id);
    if (getPreview().mode === "quicklook") openQuickLook(next);
  }, []);

  useEffect(() => {
    let deleting = false;
    const composition = watchHotkeyComposition(window);
    const report = (operation: Promise<unknown>, message = "快捷操作失败，请刷新后重试。") => {
      void operation.catch(() => notify(message, "error"));
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || composition.isComposing(e) || getDragOwner()) return;
      const o = current.current;
      const focused = document.activeElement;
      const typing = hasTypingFocus(e.target, focused);
      const action = hotkey(e, typing);
      if (!action || o.menuOpen || hasBlockingPanel() || document.querySelector('[data-testid="color-filter-popup"], [data-browse-popup]')) return;
      const quick = getPreview().mode === "quicklook";
      const index = o.items.findIndex((c) => c.asset_id === o.selectedId);
      const card = o.items[index];
      const scope = o.history.at();
      if (action === "escape") {
        if (quick) { closeQuickLook(); e.preventDefault(); }
        else if (!typing && o.cancelMulti()) e.preventDefault();
        return;
      }
      if (quick) {
        if (action === "preview") { e.preventDefault(); if (!e.repeat) closeQuickLook(); }
        else if (action === "navigate" && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
          e.preventDefault(); navigate(e.key === "ArrowLeft" ? -1 : 1);
        } else if (action === "rate") {
          e.preventDefault();
          if (!e.repeat) {
            const rating = Number(e.key);
            if (o.rate(rating)) notify(rating > 0 ? `已评为 ★${rating}` : "已清除星级", "info", 1200);
          }
        } else if (action === "tag") {
          e.preventDefault();
          if (!e.repeat) window.dispatchEvent(new CustomEvent("clipex:quicklook-tag"));
        }
        return;
      }
      const folder = folderLocation(folderRow(focused));
      const cover = focused?.closest<HTMLButtonElement>("button[data-subfolder-path]");
      if ((folder || cover) && action === "open") return; // Native button activation enters the folder.
      if ((folder || cover) && action === "navigate") return;
      if (action === "navigate") {
        const cols = Number(document.querySelector(`[data-grid-lane="${o.lane}"]`)?.getAttribute("data-grid-columns")) || 1;
        const next = o.items[gridTarget(index, o.items.length, cols, e.key)];
        if (!next) return;
        e.preventDefault();
        if (e.shiftKey) o.extend(next); else o.select(next.asset_id);
        o.scrollTo(next.asset_id);
        return;
      }
      if ((action === "open" || action === "preview") && !card) return;
      if ((action === "files" || action === "path" || action === "copyTags" || action === "pasteTags" || action === "reveal") && !o.ids.length) return;
      if (action === "trash" && !(folder ? folder.folderPath : o.ids.length)) return;
      e.preventDefault();
      if (e.repeat) return;
      switch (action) {
        case "parent": o.parent(); break;
        case "refresh": o.refresh(); break;
        case "rename": o.rename(); break;
        case "open": case "preview":
          if (focused instanceof HTMLElement) focused.blur();
          openQuickLook(card); break;
        case "all": report(o.selectAll()); break;
        case "search": document.querySelector<HTMLInputElement>("[data-library-search]")?.focus(); break;
        case "note": o.focusNote(); break;
        case "tag": o.focusTag(); break;
        case "rate": o.rate(Number(e.key)); break;
        case "undo": case "redo": report(o.history.replay(action)); break;
        case "files": case "path": case "copyTags": case "pasteTags":
          report(selectionClipboard(action, o.ids, o.history, o.refresh)); break;
        case "reveal": report(revealAsset(card?.asset_id ?? o.ids[0])); break;
        case "noDelete": notify("已禁用永久删除", "info", 2000); break;
        case "trash":
          if (!deleting) {
            deleting = true;
            report((folder ? o.trashFolder(folder) : confirmTrash(action, o.ids.length, confirmTrashAction, async () => {
              if (o.history.at() === scope) await o.trashAssets([...o.ids]);
            })).finally(() => { deleting = false; }), "无法移入回收站。");
          }
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      composition.dispose();
      window.removeEventListener("keydown", onKey);
    };
  }, [navigate]);
  return navigate;
}
