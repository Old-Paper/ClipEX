// 职责：监听素材区空白指针框选，管理滚动、预览与提交或取消。
// 输入：视口、查询 epoch、虚拟行列几何和当前按序卡片。
// 输出：内容坐标矩形、可见卡片的即时命中与起始事件处理器。
import { useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { acquireDrag, getDragOwner } from "../lib/dragLock";
import { contentPoint, gridBounds, gridContains, gridHits, MARQUEE_THRESHOLD, rectangle, scrollSpeed, type Box, type Geometry, type Point } from "../lib/selectionGeometry";
import type { Modifiers } from "../lib/selection";
import type { AssetCardView } from "../types/generated/AssetCardView";

type Options = {
  scrollRef: RefObject<HTMLDivElement | null>;
  grid: Geometry;
  items: AssetCardView[];
  epoch: number;
  onStart: () => void;
  onClear: () => void;
  onCommit: (hits: ReadonlySet<string>, keys: Modifiers) => void;
};
const INTERACTIVE = '[data-asset-id],button,input,textarea,select,a,[contenteditable],.selectable-text';

export function useMarquee(options: Options) {
  const current = useRef(options);
  current.current = options;
  const cancel = useRef<(() => void) | null>(null);
  const [preview, setPreview] = useState<{ box: Box; keys: Modifiers } | null>(null);
  useLayoutEffect(() => () => cancel.current?.(), [options.epoch, options.grid.lanes, options.grid.width, options.grid.height, options.grid.top]);
  const bounds = preview ? gridBounds(preview.box, options.grid) : null;

  function onPointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    const el = options.scrollRef.current;
    if (!el || event.button !== 0 || !event.isPrimary || getDragOwner() || cancel.current
      || !(event.target instanceof Element) || event.target.closest(INTERACTIVE)) return;
    const rect = el.getBoundingClientRect();
    if (event.clientX >= rect.left + el.clientLeft + el.clientWidth) return; // Native scrollbar.
    const release = acquireDrag("marquee");
    if (!release) return;
    el.focus({ preventScroll: true });
    const pointer = event.pointerId;
    const keys = { ctrlKey: event.ctrlKey, shiftKey: event.shiftKey };
    const start = { x: event.clientX, y: event.clientY };
    let point = start;
    let moved = false;
    let frame = 0;
    let previous = 0;
    let remainder = 0;
    let lastBox: Box | null = null;
    function viewport() {
      const rect = el!.getBoundingClientRect();
      return { x: rect.left + el!.clientLeft, y: rect.top + el!.clientTop };
    }
    const origin = contentPoint(start, viewport(), el.scrollTop);
    function box(): Box {
      const x = viewport();
      const clamped: Point = { x: Math.max(x.x, Math.min(point.x, x.x + el!.clientWidth)),
        y: Math.max(x.y, Math.min(point.y, x.y + el!.clientHeight)) };
      return rectangle(origin, contentPoint(clamped, x, el!.scrollTop));
    }
    function tick(now: number) {
      const speed = scrollSpeed(point.y - viewport().y, el!.clientHeight);
      remainder = speed === 0 ? 0 : remainder + speed * Math.min(32, previous ? now - previous : 16) / 1000;
      const step = Math.trunc(remainder);
      remainder -= step;
      if (step) el!.scrollTop += step;
      previous = now;
      const next = box();
      if (!lastBox || next.left !== lastBox.left || next.top !== lastBox.top
        || next.right !== lastBox.right || next.bottom !== lastBox.bottom) {
        lastBox = next;
        setPreview({ box: next, keys });
      }
      frame = requestAnimationFrame(tick);
    }
    function finish() {
      cancelAnimationFrame(frame);
      release?.();
      cancel.current = null;
      setPreview(null);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", interrupted);
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("blur", finish);
      if (el!.hasPointerCapture(pointer)) el!.releasePointerCapture(pointer);
    }
    function update(e: PointerEvent) {
      point = { x: e.clientX, y: e.clientY };
      if (!moved && Math.hypot(point.x - start.x, point.y - start.y) > MARQUEE_THRESHOLD) {
        moved = true;
        if (el!.isConnected && e.type === "pointermove") el!.setPointerCapture(pointer);
        frame = requestAnimationFrame(tick);
      }
    }
    function move(e: PointerEvent) { if (e.pointerId === pointer) update(e); }
    function up(e: PointerEvent) {
      if (e.pointerId !== pointer) return;
      update(e);
      if (moved) {
        const { grid, items, onCommit } = current.current;
        const ids = new Set<string>();
        for (const i of gridHits(gridBounds(box(), grid), grid.lanes, items.length)) ids.add(items[i].asset_id);
        onCommit(ids, keys);
      } else current.current.onClear();
      finish();
    }
    function interrupted(e: PointerEvent) { if (e.pointerId === pointer) finish(); }
    function key(e: KeyboardEvent) {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      finish();
    }
    cancel.current = finish;
    options.onStart();
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", interrupted);
    window.addEventListener("keydown", key, true);
    window.addEventListener("blur", finish);
  }

  function effectiveSelected(index: number, selected: boolean) {
    if (!preview || !bounds) return selected;
    const hit = gridContains(bounds, index, options.grid.lanes);
    if (preview.keys.shiftKey) return hit || selected;
    if (preview.keys.ctrlKey) return hit !== selected;
    return hit;
  }
  return { onPointerDown, box: preview?.box, effectiveSelected };
}
