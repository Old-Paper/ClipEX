// 职责：约束原生视口的几何、布局序号和工作区快照顺序。
// 输入：Rust 工作区身份、正文 CSS 矩形和主窗遮挡信息。
// 输出：可发送的矩形、不可复用的布局序号和快照接收条件。
import type { PortalViewport } from "../types/generated/PortalViewport";
import type { PortalWorkspaceView } from "../types/generated/PortalWorkspaceView";

export const EMPTY_VIEWPORT: PortalViewport = { x: 0, y: 0, width: 0, height: 0 };
let layoutSeq = 0;

export function nextLayoutSeq() {
  if (layoutSeq === 0xffffffff) throw new Error("浏览器布局序号已用尽，请重新打开主窗口。");
  return ++layoutSeq;
}

export function hasArea(bounds: PortalViewport): boolean {
  return bounds.width > 0 && bounds.height > 0;
}

export function viewportBounds(rect: PortalViewport, occluded: boolean): PortalViewport {
  if (occluded || !Object.values(rect).every((n) => Number.isFinite(n) && n <= 32768)) return EMPTY_VIEWPORT;
  const x = Math.max(0, rect.x);
  const y = Math.max(0, rect.y);
  const width = Math.max(0, rect.width + Math.min(0, rect.x));
  const height = Math.max(0, rect.height + Math.min(0, rect.y));
  return hasArea({ x, y, width, height }) ? { x, y, width, height } : EMPTY_VIEWPORT;
}

export function newerSnapshot(previous: PortalWorkspaceView, next: PortalWorkspaceView): boolean {
  if (!next.workspace_epoch) return false;
  if (previous.workspace_epoch !== next.workspace_epoch) return true;
  // Rust's u32 revision wraps; equal may carry an updated archive queue.
  return ((next.revision - previous.revision) | 0) >= 0;
}

export function viewportState(view: PortalWorkspaceView, tabId: string | null, busy: boolean) {
  if (view.status === "guard_paused") return { status: view.status, diagnostic: view.diagnostic, guardProcess: view.guard_process };
  if (busy || view.active_tab_id !== tabId) return { status: "booting" as const, diagnostic: null, guardProcess: null };
  return { status: view.status, diagnostic: view.diagnostic, guardProcess: null };
}
