// 职责：计算虚拟网格框选命中、内容坐标和边缘滚动速度。
// 输入：指针坐标、滚动偏移及虚拟布局固定几何。
// 输出：与 DOM 挂载状态无关的命中索引与限速位移。
export type Point = { x: number; y: number };
export type Box = { left: number; top: number; right: number; bottom: number };
export type Geometry = { left: number; top: number; lanes: number; width: number; height: number; gap: number };
export const MARQUEE_THRESHOLD = 4;

export function contentPoint(client: Point, viewport: Point, scrollTop: number): Point {
  return { x: client.x - viewport.x, y: client.y - viewport.y + scrollTop };
}

export function rectangle(a: Point, b: Point): Box {
  return { left: Math.min(a.x, b.x), top: Math.min(a.y, b.y), right: Math.max(a.x, b.x), bottom: Math.max(a.y, b.y) };
}

// Inclusive edges also allow purely horizontal or vertical drags to select cards.
export function gridBounds(box: Box, grid: Geometry) {
  const strideX = grid.width + grid.gap;
  const strideY = grid.height + grid.gap;
  return {
    firstCol: Math.max(0, Math.ceil((box.left - grid.left - grid.width) / strideX)),
    lastCol: Math.min(grid.lanes - 1, Math.floor((box.right - grid.left) / strideX)),
    firstRow: Math.max(0, Math.ceil((box.top - grid.top - grid.height) / strideY)),
    lastRow: Math.floor((box.bottom - grid.top) / strideY),
  };
}

type Bounds = ReturnType<typeof gridBounds>;
export function gridContains(bounds: Bounds, index: number, lanes: number): boolean {
  const col = index % lanes;
  const row = Math.floor(index / lanes);
  return row >= bounds.firstRow && row <= bounds.lastRow && col >= bounds.firstCol && col <= bounds.lastCol;
}

export function* gridHits(bounds: Bounds, lanes: number, count: number): Generator<number> {
  if (bounds.firstCol > bounds.lastCol) return;
  const lastRow = Math.min(bounds.lastRow, Math.ceil(count / lanes) - 1);
  for (let row = bounds.firstRow; row <= lastRow; row++) {
    for (let col = bounds.firstCol; col <= bounds.lastCol; col++) {
      const index = row * lanes + col;
      if (index < count) yield index;
    }
  }
}

export function scrollSpeed(y: number, height: number): number {
  if (height <= 0) return 0;
  const edge = Math.min(64, height / 2);
  const depth = y < edge ? y - edge : y > height - edge ? y - (height - edge) : 0;
  return 1200 * Math.max(-1, Math.min(1, depth / edge));
}
