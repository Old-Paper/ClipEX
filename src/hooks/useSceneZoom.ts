// 职责：拦截网页缩放并将缩放手势路由给快速预览或当前素材网格。
// 输入：网格可用状态、当前网格和工具栏尺寸偏好。
// 输出：共享画面变换、鼠标平移与持久化卡片尺寸。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { constrain, FIT, GRID_SIZE, GRID_SIZE_KEY, gridSize, gridWheel, readGridSize, wheelPixels, zoomAt, zoomKey } from "../lib/zoom";
import { isTypingTarget } from "../lib/media";
import { getPreview, usePreview } from "../preview/store";
import { getDragOwner } from "../lib/dragLock";

const GRID = '[data-asset-layout="grid"]';
const SURFACE = "[data-quicklook-zoom]";

export function useSceneZoom(gridEnabled: boolean, activeGrid: "browse" | "inbox") {
  const [size, setSize] = useState(() => {
    try { return readGridSize(window.localStorage); } catch { return GRID_SIZE.initial; }
  });
  const root = useRef<HTMLDivElement>(null);
  const transform = useRef(FIT);
  const cardId = usePreview((s) => s.mode === "quicklook" ? s.card?.asset_id : null);
  const cancelPan = useRef<() => void>(() => {});
  const show = (next: typeof FIT) => {
    transform.current = next;
    const style = root.current?.style;
    style?.setProperty("--quick-scale", String(next.scale));
    style?.setProperty("--quick-x", `${next.x}px`);
    style?.setProperty("--quick-y", `${next.y}px`);
  };
  useLayoutEffect(() => { cancelPan.current(); show(FIT); }, [cardId]);
  useEffect(() => {
    try { window.localStorage.setItem(GRID_SIZE_KEY, String(gridSize(size))); } catch { /* storage is optional */ }
  }, [size]);
  useEffect(() => {
    const surface = () => {
      const view = root.current?.querySelector<HTMLElement>("[data-quicklook-viewport]");
      const images = root.current?.querySelectorAll<HTMLElement>(SURFACE);
      if (!view || !images) return null;
      const image = Array.from(images).reverse().find((el) => el.offsetWidth && el.offsetHeight && getComputedStyle(el).visibility === "visible");
      if (!image) return null;
      return { view: view.getBoundingClientRect(), image: { width: image.offsetWidth, height: image.offsetHeight } };
    };
    const quick = () => getPreview().mode === "quicklook";
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey) return;
      event.preventDefault();
      event.stopPropagation();
      if (getDragOwner()) return;
      const element = event.target instanceof Element ? event.target : null;
      if (quick()) {
        const geometry = surface();
        if (!geometry) return;
        const { view, image } = geometry;
        const x = event.clientX - view.left, y = event.clientY - view.top;
        if (x < 0 || y < 0 || x > view.width || y > view.height) return;
        show(zoomAt(transform.current, { x: x - view.width / 2, y: y - view.height / 2 },
          -wheelPixels(event.deltaY, event.deltaMode, view.height), view, image));
      } else if (gridEnabled) {
        const grid = element?.closest(GRID);
        if (grid) setSize((n) => gridWheel(n, -wheelPixels(event.deltaY, event.deltaMode, grid.clientHeight)));
      }
    };
    const onKey = (event: KeyboardEvent) => {
      const action = event.ctrlKey && !event.altKey && !event.metaKey && zoomKey(event.key, event.code);
      if (!action) return;
      event.preventDefault();
      event.stopPropagation();
      if (getDragOwner() || event.isComposing) return;
      if (quick()) {
        if (action === "reset") show(FIT);
      } else if (gridEnabled && !isTypingTarget(event.target)
        && root.current?.querySelector(`${GRID}[data-grid-lane="${activeGrid}"]`)) {
        setSize((n) => action === "reset" ? GRID_SIZE.initial : gridSize(n + (action === "in" ? 1 : -1) * GRID_SIZE.keyStep));
      }
    };
    const onDouble = (event: MouseEvent) => {
      if (quick() && event.target instanceof Element && event.target.closest(SURFACE)) show(FIT);
    };
    let pan: { id: number; left: number; top: number; origin: typeof FIT; target: Element; moved: boolean } | null = null;
    let suppressClick = false;
    const end = () => {
      const current = pan;
      pan = null;
      if (current?.target.hasPointerCapture(current.id)) current.target.releasePointerCapture(current.id);
    };
    cancelPan.current = end;
    const onDown = (event: PointerEvent) => {
      suppressClick = false;
      if (!quick() || pan || event.button !== 0 || !(event.target instanceof Element) || !event.target.closest(SURFACE)) return;
      const geometry = surface();
      if (!geometry || (geometry.image.width * transform.current.scale <= geometry.view.width
        && geometry.image.height * transform.current.scale <= geometry.view.height)) return;
      pan = { id: event.pointerId, left: event.clientX, top: event.clientY, origin: transform.current, target: event.target, moved: false };
    };
    const onMove = (event: PointerEvent) => {
      if (!pan || pan.id !== event.pointerId) return;
      const geometry = surface();
      if (!geometry) { end(); return; }
      const x = event.clientX - pan.left, y = event.clientY - pan.top;
      if (!pan.moved && Math.hypot(x, y) < 4) return;
      if (!pan.moved) { pan.target.setPointerCapture(event.pointerId); pan.moved = true; }
      suppressClick = true;
      show(constrain({ ...pan.origin, x: pan.origin.x + x, y: pan.origin.y + y }, geometry.view, geometry.image));
    };
    const onEnd = (event: PointerEvent) => { if (pan?.id === event.pointerId) end(); };
    const onClick = (event: MouseEvent) => {
      if (!suppressClick || event.detail === 0) return;
      suppressClick = false;
      event.preventDefault();
      event.stopPropagation();
    };
    const onResize = () => {
      const geometry = surface();
      if (geometry) show(constrain(transform.current, geometry.view, geometry.image));
    };
    window.addEventListener("wheel", onWheel, { capture: true, passive: false });
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("dblclick", onDouble, true);
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("pointermove", onMove, true);
    window.addEventListener("pointerup", onEnd, true);
    window.addEventListener("pointercancel", onEnd, true);
    window.addEventListener("lostpointercapture", onEnd, true);
    window.addEventListener("click", onClick, true);
    window.addEventListener("blur", end);
    window.addEventListener("resize", onResize);
    return () => {
      end();
      window.removeEventListener("wheel", onWheel, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("dblclick", onDouble, true);
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("pointermove", onMove, true);
      window.removeEventListener("pointerup", onEnd, true);
      window.removeEventListener("pointercancel", onEnd, true);
      window.removeEventListener("lostpointercapture", onEnd, true);
      window.removeEventListener("click", onClick, true);
      window.removeEventListener("blur", end);
      window.removeEventListener("resize", onResize);
    };
  }, [gridEnabled, activeGrid]);
  return { root, thumbSize: gridSize(size), setThumbSize: (value: number) => setSize(gridSize(value)) };
}
