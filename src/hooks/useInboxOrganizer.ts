// 职责：读取根级未分类计数、维持当前库整理状态并校验内部拖放。
// 输入：活动库代次、未分类卡片拖拽及同库目录命中。
// 输出：独立的整理窗格状态、受限移动及索引刷新。
import { dragCount } from "../lib/dragCount";
import { moveWithHistory } from "../lib/moveHistory";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { errorText } from "../api/ipc";
import { acquireDrag, getDragOwner } from "../lib/dragLock";
import { hasBlockingPanel, type FolderLocation } from "../lib/folderSidebar";
import { notify } from "../lib/notice";
import { stopAllPreview } from "../preview/engine";
import { portal } from "../portal/ipc";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { PortalInboxCount } from "../types/generated/PortalInboxCount";
import type { Library } from "./useLibrary";

export const INBOX_PATH = "未分类";

export function useInboxCounts({ rootsLoaded, roots, reloadToken, portalRevision, indexRevision, inboxIndexRevision, scopeEpoch, readScope }: Library) {
  const [snapshot, setSnapshot] = useState<PortalInboxCount[] | null>(null);
  useEffect(() => {
    if (!rootsLoaded) return;
    let live = true;
    void portal.inboxCounts().then((rows) => {
      if (live && readScope().scopeEpoch === scopeEpoch) setSnapshot(rows);
    }).catch((error: unknown) => {
      if (live && readScope().scopeEpoch === scopeEpoch) {
        setSnapshot(null);
        notify(`无法读取未分类计数：${errorText(error)}`, "error");
      }
    });
    return () => { live = false; };
  }, [rootsLoaded, roots, reloadToken, portalRevision, indexRevision, inboxIndexRevision, scopeEpoch, readScope]);
  return snapshot?.filter(({ root_id }) => roots.some((root) => root.root_id === root_id)) ?? null;
}

type DropSurface = "main" | "tree" | "cover";
type DropHit = { path: string; key: string };
export type InboxDrop = (location: FolderLocation, surface: DropSurface) => {
  "data-inbox-drop-folder": string;
  "data-inbox-drop-surface": DropSurface;
  "data-inbox-drop-root": string;
  "data-inbox-drop-active": true | undefined;
} | undefined;

type Gesture = {
  rootId: string;
  epoch: number;
  assetIds: string[];
  pointerId: number;
  x: number;
  y: number;
  release: (() => void) | null;
};
const THRESHOLD = 7;
const dropKey = (surface: string, path: string) => `${surface}:${path}`;

function hitTest(gesture: Gesture, event: PointerEvent): DropHit | null {
  const hit = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-inbox-drop-surface]");
  const path = hit?.dataset.inboxDropFolder;
  const surface = hit?.dataset.inboxDropSurface;
  if (path === undefined || !surface || hit?.dataset.inboxDropRoot !== gesture.rootId || path === INBOX_PATH) return null;
  return { path, key: dropKey(surface, path) };
}

export function useInboxOrganizer(lib: Library, hidden: boolean) {
  const { rootId, scopeEpoch, readScope, refreshLibrary } = lib;
  const [opened, setOpened] = useState<number | null>(null);
  const [hovered, setHovered] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const gesture = useRef<Gesture | null>(null);
  const history = useRef(lib.history);
  history.current = lib.history;
  const badge = useRef<ReturnType<typeof dragCount>>(undefined);
  const busy = useRef(false);
  const open = !hidden && rootId !== null && opened === scopeEpoch;
  const canDrop = useRef(open);
  canDrop.current = open;
  const clickGuard = useRef(0);
  const clear = useCallback(() => {
    if (gesture.current?.release) {
      gesture.current.release();
      clickGuard.current = performance.now() + 350;
    }
    badge.current?.remove();
    badge.current = undefined;
    gesture.current = null;
    setHovered(null);
    setDragging(false);
  }, []);
  useLayoutEffect(() => { if (!open) clear(); }, [open, clear]);
  const close = useCallback(() => { setOpened(null); clear(); }, [clear]);
  const toggle = () => { if (open) close(); else if (!hidden && rootId) setOpened(scopeEpoch); };

  useEffect(() => {
    function valid(active: Gesture) {
      const scope = readScope();
      return canDrop.current && !busy.current && !hasBlockingPanel()
        && scope.scopeEpoch === active.epoch && scope.activeRootId === active.rootId;
    }
    function move(event: PointerEvent) {
      const active = gesture.current;
      if (!active || event.pointerId !== active.pointerId) return;
      if (!(event.buttons & 1) || !valid(active)) { clear(); return; }
      if (!active.release) {
        if (Math.hypot(event.clientX - active.x, event.clientY - active.y) < THRESHOLD) return;
        if (active.assetIds.length > 200) { clear(); notify("一次最多拖动 200 项素材。", "error"); return; }
        const release = acquireDrag("inbox");
        if (!release) { clear(); return; }
        active.release = release;
        badge.current = dragCount(active.assetIds.length);
        stopAllPreview();
        setDragging(true);
      }
      event.preventDefault();
      badge.current?.move(event.clientX, event.clientY);
      setHovered(hitTest(active, event)?.key ?? null);
    }
    function up(event: PointerEvent) {
      const active = gesture.current;
      if (event.button !== 0 || !active || event.pointerId !== active.pointerId) return;
      const next = active.release && valid(active) ? hitTest(active, event) : null;
      if (active.release) event.preventDefault();
      clear();
      if (!next) return;
      busy.current = true;
      void (async () => {
        try {
          const moved = await moveWithHistory(history.current, active.epoch, active.rootId, active.assetIds, next.path, true);
          await refreshLibrary();
          if (readScope().scopeEpoch === active.epoch) notify(`已移动 ${moved} 项素材。`, "success");
        } catch (error) {
          if (readScope().scopeEpoch === active.epoch) notify(`移动素材失败：${errorText(error)}`, "error");
        } finally { busy.current = false; }
      })();
    }
    function cancel(event: PointerEvent) { if (gesture.current?.pointerId === event.pointerId) clear(); }
    function leave(event: PointerEvent) { if (event.relatedTarget === null) cancel(event); }
    function visibility() { if (document.hidden) clear(); }
    function escape(event: KeyboardEvent) {
      if (event.key !== "Escape" || !gesture.current) return;
      if (gesture.current.release) { event.preventDefault(); event.stopPropagation(); }
      clear();
    }
    function down() { clear(); clickGuard.current = 0; }
    function click(event: MouseEvent) {
      if (event.detail === 0 || performance.now() > clickGuard.current) return;
      clickGuard.current = 0;
      event.preventDefault();
      event.stopPropagation();
    }
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("pointermove", move, { passive: false });
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("blur", clear);
    window.addEventListener("keydown", escape, true);
    window.addEventListener("click", click, true);
    document.documentElement.addEventListener("pointerleave", leave);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("blur", clear);
      window.removeEventListener("keydown", escape, true);
      window.removeEventListener("click", click, true);
      document.documentElement.removeEventListener("pointerleave", leave);
      document.removeEventListener("visibilitychange", visibility);
      gesture.current?.release?.();
      badge.current?.remove();
    badge.current = undefined;
    gesture.current = null;
    };
  }, [readScope, refreshLibrary, clear]);

  function start(event: ReactPointerEvent<HTMLElement>, card: AssetCardView, selectedIds: ReadonlySet<string>) {
    if (!open || !rootId || readScope().scopeEpoch !== scopeEpoch || busy.current || getDragOwner() || hasBlockingPanel()
      || event.button !== 0 || !event.isPrimary || event.pointerType !== "mouse") return;
    const assetIds = [card.asset_id];
    if (selectedIds.has(card.asset_id)) {
      for (const item of selectedIds) {
        if (item !== card.asset_id) assetIds.push(item);
        if (assetIds.length === 201) break;
      }
    }
    gesture.current = { rootId, epoch: scopeEpoch, assetIds, pointerId: event.pointerId, x: event.clientX, y: event.clientY, release: null };
  }

  const target: InboxDrop = (location, surface) => {
    const path = location.folderPath ?? "";
    if (!open || location.rootId !== rootId || path === INBOX_PATH) return;
    return {
      "data-inbox-drop-folder": path,
      "data-inbox-drop-surface": surface,
      "data-inbox-drop-root": location.rootId,
      "data-inbox-drop-active": hovered === dropKey(surface, path) || undefined,
    };
  };

  return { open, toggle, close, start, target, dragging };
}
