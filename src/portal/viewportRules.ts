// 职责：判定当前标签可用状态，管理原生视口同步去重。
// 输入：命令代数、Rust 状态快照、CSS 矩形、像素倍率及调整结果。
// 输出：不会提前标记就绪的界面状态与可重送的调整请求。
import type { PortalDiagnostic } from "../types/generated/PortalDiagnostic";
import type { PortalViewport } from "../types/generated/PortalViewport";
import type { PortalWorkspaceView } from "../types/generated/PortalWorkspaceView";

type Status = PortalWorkspaceView["status"];
export type Attempt = { kind: "pending" } | { kind: "observing"; floor: number; failure: PortalDiagnostic | null };

export function viewportState(view: PortalWorkspaceView, revision: number, siteId: string, attempt: Attempt) {
  const booting = { status: "booting" as const, diagnostic: null, guardProcess: null };
  if (attempt.kind === "pending") return booting;
  const { floor, failure } = attempt;
  if (revision > floor) {
    // 快照读取失败可由后一份有效快照覆盖；启动命令被拒绝时，不显示旧控制器就绪。
    const activationRejected = failure !== null && failure.stage !== "state";
    if (view.active_site_id === siteId && (!activationRejected || view.status === "error" || view.status === "guard_paused")) {
      return { status: view.status, diagnostic: view.diagnostic, guardProcess: view.guard_process };
    }
    if (!activationRejected && view.active_site_id === null && view.status === "sleeping") {
      return { status: "sleeping" as const, diagnostic: null, guardProcess: null };
    }
  }
  return failure ? { status: "error" as const, diagnostic: failure, guardProcess: null } : booting;
}

export function hasArea(bounds: PortalViewport): boolean {
  return bounds.width > 0 && bounds.height > 0;
}

export function canResize(status: Status): boolean {
  return status === "booting" || status === "ready";
}

export function createResizeGate() {
  let epoch = 0;
  let readyKey: string | null = null;
  return {
    reset() {
      epoch++;
      readyKey = null;
    },
    begin(status: Status, bounds: PortalViewport, dpr: number) {
      if (!canResize(status)) return null;
      const key = `${bounds.x},${bounds.y},${bounds.width},${bounds.height}@${dpr}`;
      if (status === "ready" && key === readyKey) return null;
      // 布局可能已部分更新后才报错，失败时旧缓存也不可复用。
      readyKey = null;
      const started = ++epoch;
      return () => {
        if (status === "ready" && started === epoch) readyKey = key;
      };
    },
  };
}
