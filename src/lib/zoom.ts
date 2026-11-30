// 职责：共享视口缩放、平移及卡片尺寸的纯计算。
// 输入：光标、滚轮量、视口与适应窗口时的画面大小。
// 输出：受限变换、卡片偏好与可识别的缩放快捷键。
export type Point = { x: number; y: number };
export type Size = { width: number; height: number };
export type Transform = Point & { scale: number };
export const FIT: Transform = { x: 0, y: 0, scale: 1 };
export const GRID_SIZE = { min: 120, max: 360, initial: 200, keyStep: 20 };
export const GRID_SIZE_KEY = "clipex.grid-size";
const clamp = (n: number, min: number, max: number) => Math.max(min, Math.min(max, n));

export function constrain(transform: Transform, view: Size, image: Size): Transform {
  const limit = (shown: number, viewport: number) => Math.max(0, (shown * transform.scale - viewport) / 2);
  const x = limit(image.width, view.width);
  const y = limit(image.height, view.height);
  return { scale: transform.scale, x: x ? clamp(transform.x, -x, x) : 0, y: y ? clamp(transform.y, -y, y) : 0 };
}

export function zoomAt(old: Transform, cursor: Point, amount: number, view: Size, image: Size): Transform {
  const scale = clamp(old.scale * Math.exp(amount * 0.002), 0.1, 16);
  const ratio = scale / old.scale;
  return constrain({ scale, x: cursor.x + (old.x - cursor.x) * ratio, y: cursor.y + (old.y - cursor.y) * ratio }, view, image);
}

export function wheelPixels(delta: number, mode: number, page: number) {
  return delta * (mode === 1 ? 16 : mode === 2 ? page : 1);
}

export function gridSize(value: number): number {
  return Number.isFinite(value) ? clamp(Math.round(value), GRID_SIZE.min, GRID_SIZE.max) : GRID_SIZE.initial;
}

export function gridWheel(size: number, pixels: number): number {
  return clamp(size * Math.exp(pixels * 0.0015), GRID_SIZE.min, GRID_SIZE.max);
}

export function readGridSize(storage: Pick<Storage, "getItem">): number {
  try { return gridSize(Number(storage.getItem(GRID_SIZE_KEY) || GRID_SIZE.initial)); }
  catch { return GRID_SIZE.initial; }
}

export type ZoomKey = "in" | "out" | "reset";
export function zoomKey(key: string, code: string): ZoomKey | null {
  if (key === "+" || key === "=" || code === "NumpadAdd") return "in";
  if (key === "-" || key === "_" || code === "NumpadSubtract") return "out";
  if (key === "0" || code === "Numpad0") return "reset";
  return null;
}

export function rowAnchor(offset: number, start: number, rowStep: number, lanes: number, count: number) {
  if (offset < start || !count) return null;
  const row = Math.floor((offset - start) / rowStep);
  return { index: Math.min(row * lanes, count - 1), inset: offset - start - row * rowStep };
}
