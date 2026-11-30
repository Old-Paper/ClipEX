// 职责：识别目录按压拖动，计算内移或同级排序，统一释放状态。
// 输入：目录行、指针坐标、当前排序模式和共享拖动租约。
// 输出：目录命中提示及单次移动或排序动作，不发起原生文件拖放。
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { acquireDrag, getDragOwner } from "../lib/dragLock";
import { folderLocation, folderRow, hasBlockingPanel, parentPath, sameFolder, type FolderLocation } from "../lib/folderSidebar";
import { cancelHover } from "../preview/engine";

export interface FolderDrop {
  target: FolderLocation;
  edge: "before" | "after" | "inside";
}

interface Options {
  manual: boolean;
  disabled: boolean;
  commit: (source: FolderLocation, drop: FolderDrop) => void;
}

const THRESHOLD = 7;

function hitTest(source: FolderLocation, event: PointerEvent, manual: boolean): FolderDrop | null {
  const row = folderRow(document.elementFromPoint(event.clientX, event.clientY));
  const target = folderLocation(row);
  if (!target || !row || !source.folderPath || sameFolder(source, target)) return null;
  if (target.rootId !== source.rootId || target.folderPath?.startsWith(`${source.folderPath}/`)) return null;
  const rect = row.getBoundingClientRect();
  const fraction = (event.clientY - rect.top) / rect.height;
  if (fraction < 0.25 || fraction > 0.75) {
    if (!manual || !target.folderPath || parentPath(source.folderPath) !== parentPath(target.folderPath)) return null;
    return { target, edge: fraction < 0.25 ? "before" : "after" };
  }
  if (parentPath(source.folderPath) === target.folderPath) return null;
  return { target, edge: "inside" };
}

interface Gesture {
  source: FolderLocation;
  pointer: number;
  x: number;
  y: number;
  release: (() => void) | null;
}

export function useFolderDrag(options: Options) {
  const current = useRef(options);
  current.current = options;
  const gesture = useRef<Gesture | null>(null);
  const [source, setSource] = useState<FolderLocation | null>(null);
  const [drop, setDrop] = useState<FolderDrop | null>(null);

  useEffect(() => {
    let blockClick = false;
    let clickTimer: number | undefined;

    function finish() {
      const last = gesture.current;
      gesture.current = null;
      if (!last?.release) return;
      last.release();
      setSource(null);
      setDrop(null);
      blockClick = true;
      window.clearTimeout(clickTimer);
      clickTimer = window.setTimeout(() => { blockClick = false; }, 350);
    }

    function onMove(event: PointerEvent) {
      const active = gesture.current;
      if (!active || active.pointer !== event.pointerId) return;
      if (current.current.disabled || hasBlockingPanel() || !(event.buttons & 1)) {
        finish();
        return;
      }
      if (!active.release) {
        if (Math.hypot(event.clientX - active.x, event.clientY - active.y) < THRESHOLD) return;
        active.release = acquireDrag("folder");
        if (!active.release) {
          gesture.current = null;
          return;
        }
        cancelHover();
        setSource(active.source);
      }
      event.preventDefault();
      const next = hitTest(active.source, event, current.current.manual);
      setDrop((previous) => previous?.edge === next?.edge && sameFolder(previous?.target ?? null, next?.target ?? null)
        ? previous : next);
    }

    function onUp(event: PointerEvent) {
      const active = gesture.current;
      if (!active || active.pointer !== event.pointerId) return;
      const next = active.release && !current.current.disabled && !hasBlockingPanel()
        ? hitTest(active.source, event, current.current.manual) : null;
      if (active.release) event.preventDefault();
      finish();
      if (next) current.current.commit(active.source, next);
    }

    function onCancel(event: PointerEvent) {
      if (event.pointerId === gesture.current?.pointer) finish();
    }

    function onLeave(event: PointerEvent) {
      if (event.relatedTarget === null) onCancel(event);
    }

    function onVisibility() {
      if (document.hidden) finish();
    }

    function onKey(event: KeyboardEvent) {
      if (event.key !== "Escape" || !gesture.current) return;
      if (gesture.current.release) {
        event.preventDefault();
        event.stopPropagation();
      }
      finish();
    }

    function onPointerDown() {
      finish();
      blockClick = false;
    }
    function suppressClick(event: MouseEvent) {
      if (!blockClick || event.detail === 0) return;
      blockClick = false;
      event.preventDefault();
      event.stopPropagation();
    }

    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("pointermove", onMove, { passive: false });
    window.addEventListener("pointerup", onUp, true);
    window.addEventListener("pointercancel", onCancel);
    document.documentElement.addEventListener("pointerleave", onLeave);
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("blur", finish);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("click", suppressClick, true);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp, true);
      window.removeEventListener("pointercancel", onCancel);
      document.documentElement.removeEventListener("pointerleave", onLeave);
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("blur", finish);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("click", suppressClick, true);
      window.clearTimeout(clickTimer);
      gesture.current?.release?.();
      gesture.current = null;
    };
  }, []);

  function start(event: ReactPointerEvent<HTMLButtonElement>, location: FolderLocation) {
    if (event.button !== 0 || !event.isPrimary || event.pointerType !== "mouse" || !location.folderPath
      || options.disabled || hasBlockingPanel() || getDragOwner()) return;
    gesture.current = { source: location, pointer: event.pointerId, x: event.clientX, y: event.clientY, release: null };
  }

  return { start, source, drop };
}
