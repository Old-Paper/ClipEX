// 职责：以隐藏矩形开始标签交接，并通知前端在命令完成后重送真实几何。
// 输入：标签快照、用户选择及原生导航命令。
// 输出：需要切换或唤醒时才激活；每次成功交接只触发一次重测。
import type { PortalViewport } from "../types/generated/PortalViewport";
import type { PortalWorkspaceView } from "../types/generated/PortalWorkspaceView";
import { EMPTY_VIEWPORT } from "./viewportRules.ts";

export function needsTabActivation(current: PortalWorkspaceView, tabId: string): boolean {
  return current.active_tab_id !== tabId || current.status !== "ready";
}

export const RESET_VIEWPORT = Symbol("portal viewport reset");

export async function handoffViewport(send: (bounds: PortalViewport) => Promise<void>) {
  await send(EMPTY_VIEWPORT);
  // Even with unchanged ready state and DOM geometry, the native bounds have now been reset.
  return RESET_VIEWPORT;
}
