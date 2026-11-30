// 职责：协调浏览区素材拖放、封面高亮和对外 OLE 拖出。
// 输入：范围、可见封面、指针事件和排序后的选中素材。
// 输出：同库移动请求；跨出窗口时交回既有的原生拖放。
import { moveWithHistory } from "../lib/moveHistory";
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { errorText } from "../api/ipc";
import { acquireDrag, getDragOwner } from "../lib/dragLock";
import { dragCount } from "../lib/dragCount";
import { folderLocation, folderRow, hasBlockingPanel } from "../lib/folderSidebar";
import { notify } from "../lib/notice";
import { stopAllPreview } from "../preview/engine";
import { endScrub } from "../preview/scrub";
import type { AssetCardView } from "../types/generated/AssetCardView";
import { beginDrag, DRAG_THRESHOLD_PX, INTERACTIVE } from "./useAssetDrag";
import type { Library } from "./useLibrary";

type Gesture = {
  rootId: string; ids: string[]; count: number; pointer: number; x: number; y: number;
  scope: number; folder: string | null; release?: () => void;
};

export function useCoverDrop(lib: Library, enabled: boolean) {
  const { rootId, folderRelPath, scopeEpoch, readScope, refreshLibrary } = lib;
  const config = useRef({ enabled, folderRelPath });
  config.current = { enabled, folderRelPath };
  const active = useRef<Gesture | null>(null);
  const history = useRef(lib.history);
  history.current = lib.history;
  const busy = useRef(false);
  const [highlight, setHighlight] = useState<string | null>(null);

  useEffect(() => {
    let badge: ReturnType<typeof dragCount>;
    let blockClick = false;
    let timer: number | undefined;
    function valid(gesture: Gesture) {
      const scope = readScope();
      return config.current.enabled && config.current.folderRelPath === gesture.folder
        && scope.scopeEpoch === gesture.scope && scope.activeRootId === gesture.rootId && !hasBlockingPanel();
    }
    function clear(guard = false) {
      const gesture = active.current;
      active.current = null;
      gesture?.release?.();
      badge?.remove();
      badge = undefined;
      setHighlight(null);
      if (guard) {
        blockClick = true;
        window.clearTimeout(timer);
        timer = window.setTimeout(() => { blockClick = false; }, 350);
      }
    }
    function hit(gesture: Gesture, event: PointerEvent) {
      const element = document.elementFromPoint(event.clientX, event.clientY);
      const cover = element?.closest<HTMLElement>("[data-cover-root]");
      const row = folderLocation(folderRow(element));
      const path = cover?.dataset.coverRoot === gesture.rootId ? cover.dataset.subfolderPath
        : row?.rootId === gesture.rootId ? row.folderPath ?? "" : undefined;
      return path === undefined || path === (gesture.folder ?? "") ? null : path;
    }
    function exportDrag(gesture: Gesture) {
      if (!valid(gesture)) { clear(); return; }
      clear();
      void beginDrag(gesture.ids);
    }
    function move(event: PointerEvent) {
      const gesture = active.current;
      if (!gesture || gesture.pointer !== event.pointerId) return;
      if (!(event.buttons & 1) || !valid(gesture)) { clear(); return; }
      if (!gesture.release) {
        if (Math.hypot(event.clientX - gesture.x, event.clientY - gesture.y) < DRAG_THRESHOLD_PX) return;
        const release = acquireDrag("inbox");
        if (!release) { clear(); return; }
        gesture.release = release;
        badge = dragCount(gesture.count);
        endScrub();
        stopAllPreview();
      }
      badge?.move(event.clientX, event.clientY);
      event.preventDefault();
      if (event.clientX < 0 || event.clientY < 0 || event.clientX >= window.innerWidth || event.clientY >= window.innerHeight) {
        exportDrag(gesture);
      } else {
        setHighlight(hit(gesture, event));
      }
    }
    function up(event: PointerEvent) {
      const gesture = active.current;
      if (!gesture || gesture.pointer !== event.pointerId) return;
      const target = gesture.release && valid(gesture) ? hit(gesture, event) : null;
      if (gesture.release) event.preventDefault();
      clear(Boolean(gesture.release));
      if (target === null) return;
      if (gesture.ids.length > 200) {
        notify("一次最多移动 200 项素材，请缩小选择。", "error");
        return;
      }
      busy.current = true;
      void moveWithHistory(history.current, gesture.scope, gesture.rootId, gesture.ids, target, false).then(async (moved) => {
        await refreshLibrary();
        if (readScope().scopeEpoch === gesture.scope) notify(`已移动 ${moved} 项素材。`, "success");
      }).catch((error: unknown) => {
        if (readScope().scopeEpoch === gesture.scope) notify(`移动素材失败：${errorText(error)}`, "error");
      }).finally(() => { busy.current = false; });
    }
    function leave(event: PointerEvent) {
      const gesture = active.current;
      if (gesture?.pointer === event.pointerId && event.relatedTarget === null && event.buttons & 1
        && (gesture.release || Math.hypot(event.clientX - gesture.x, event.clientY - gesture.y) >= DRAG_THRESHOLD_PX)) {
        exportDrag(gesture);
      }
    }
    function cancel() { clear(); }
    function down() { clear(); blockClick = false; }
    function escape(event: KeyboardEvent) {
      if (event.key !== "Escape" || !active.current) return;
      if (active.current.release) { event.preventDefault(); event.stopPropagation(); }
      clear(Boolean(active.current.release));
    }
    function click(event: MouseEvent) {
      if (!blockClick || event.detail === 0) return;
      blockClick = false;
      badge?.move(event.clientX, event.clientY);
      event.preventDefault();
      event.stopPropagation();
    }
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("pointermove", move, { passive: false });
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", escape, true);
    window.addEventListener("click", click, true);
    document.documentElement.addEventListener("pointerleave", leave);
    document.addEventListener("visibilitychange", cancel);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", escape, true);
      window.removeEventListener("click", click, true);
      document.documentElement.removeEventListener("pointerleave", leave);
      document.removeEventListener("visibilitychange", cancel);
      badge?.remove();
      active.current?.release?.();
      active.current = null;
    };
  }, [readScope, refreshLibrary]);

  function start(event: ReactPointerEvent<HTMLElement>, asset: AssetCardView, selected: ReadonlySet<string>): boolean {
    if (!enabled || !rootId || event.button !== 0 || !event.isPrimary || event.pointerType !== "mouse"
      || busy.current || getDragOwner() || hasBlockingPanel()
      || (event.target instanceof Element && event.target.closest(INTERACTIVE))) return false;
    const id = asset.asset_id;
    const ids = [id];
    if (selected.has(id)) {
      for (const item of selected) {
        if (item !== id) ids.push(item);
        if (ids.length === 201) break;
      }
    }
    active.current = { rootId, ids, count: selected.has(id) ? selected.size : 1, pointer: event.pointerId, x: event.clientX, y: event.clientY,
      scope: scopeEpoch, folder: folderRelPath };
    return true;
  }

  return { start, highlight: enabled ? highlight : null };
}
