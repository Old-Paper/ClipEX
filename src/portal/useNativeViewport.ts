// 职责：把专用 DOM 视口的真实矩形同步给外部原生子 WebView。
// 输入：活动站点、Rust 生命周期、窗口/DPI 布局变化和显式休眠／重试操作。
// 输出：受代数约束的创建、隐藏、调整和销毁请求；不使用 iframe。
import { useLayoutEffect, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { notify } from "../lib/notice";
import type { PortalDiagnostic } from "../types/generated/PortalDiagnostic";
import type { PortalSite } from "../types/generated/PortalSite";
import type { PortalViewport } from "../types/generated/PortalViewport";
import type { PortalViewportStatus } from "../types/generated/PortalViewportStatus";
import { portal } from "./ipc";
import type { PortalWorkspace } from "./usePortalWorkspace";
import { canResize, createResizeGate, hasArea, viewportState, type Attempt } from "./viewportRules";

function measure(node: HTMLElement): PortalViewport {
  const { x, y, width, height } = node.getBoundingClientRect();
  return { x, y, width, height };
}

function diagnostic(stage: string, fallback: string, error: unknown): PortalDiagnostic {
  if (typeof error === "object" && error !== null && "code" in error && "message" in error
    && typeof error.code === "string" && typeof error.message === "string") {
    return { stage, code: error.code, message: error.message };
  }
  return { stage, code: fallback, message: "无法完成素材网请求，请重试。" };
}

export function useNativeViewport(site: PortalSite, workspace: PortalWorkspace) {
  const { sequence, refresh, latestStateRequest, mode, effectiveTargets, includeWebTags, includeCertificate, view, viewRevision } = workspace;
  const node = useRef<HTMLDivElement>(null);
  const [attempt, setAttempt] = useState<Attempt>({ kind: "pending" });
  const [retryCount, setRetryCount] = useState(0);
  const [sleepingRequest, setSleepingRequest] = useState(false);
  const sleepPending = useRef(false);
  const current = viewportState(view, viewRevision, site.id, attempt);
  const status = sleepingRequest ? "sleeping" : current.status;
  const viewportSync = useRef<((next: PortalViewportStatus) => void) | null>(null);
  const needsHide = useRef(false);
  const details = useRef({ mode, effectiveTargets, includeWebTags, includeCertificate, resumeUrl: null as string | null });
  details.current = { mode, effectiveTargets, includeWebTags, includeCertificate, resumeUrl: view.tabs.find(({ id }) => id === site.id)?.url ?? null };

  useLayoutEffect(() => () => {
    // 重试必须保留 Rust 记录的失败目标；仅离开视口时隐藏。
    if (needsHide.current) void sequence(portal.hide).catch(() => {});
    needsHide.current = false;
  }, [site, sequence]);

  useLayoutEffect(() => {
    const element = node.current;
    if (!element) return;
    let live = true;
    let started = false;
    let activated = false;
    let phase: typeof status = "booting";
    let resizeQueued = false;
    let resizeDirty = false;
    let frame = 0;
    let dprQuery: MediaQueryList | null = null;
    const gate = createResizeGate();
    let occluded = document.querySelector("dialog:modal") !== null;
    const bounds = () => occluded ? { x: 0, y: 0, width: 0, height: 0 } : measure(element);
    // An HTML top layer cannot paint over a sibling HWND. Collapse only the native rectangle.
    const dialogs = new MutationObserver(() => {
      const modal = document.querySelector("dialog:modal") !== null;
      if (occluded === modal) return;
      occluded = modal;
      schedule();
    });
    dialogs.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["open"] });

    async function activate(bounds: PortalViewport) {
      let failure: PortalDiagnostic | null = null;
      try {
        await sequence(async () => {
          if (!live) return;
          const { mode, effectiveTargets, includeWebTags, includeCertificate, resumeUrl } = details.current;
          await portal.settings(mode, effectiveTargets, includeWebTags, includeCertificate);
          if (!live) return;
          needsHide.current = true;
          // Pixabay 的旧标签由原生记录恢复；显式关闭后的新标签不使用异步 UI 快照中的旧地址。
          await portal.activate(site, site.id === "pixabay" ? null : resumeUrl, bounds, retryCount > 0);
        });
      } catch (error) {
        failure = diagnostic("activate", "portal_activate_failed", error);
      }
      if (!live) return;
      activated = !failure;
      const floor = latestStateRequest();
      setAttempt({ kind: "observing", floor, failure });
      if (activated) schedule();
      try {
        await refresh();
      } catch (error) {
        if (live && !failure) setAttempt({ kind: "observing", floor, failure: diagnostic("state", "portal_state_failed", error) });
      }
    }

    function sync() {
      frame = 0;
      if (!live || !element || sleepPending.current) return;
      if (!started) {
        const initial = bounds();
        // 折叠视口可以隐藏现有控制器，不能用来启动一个新控制器。
        if (!hasArea(initial)) return;
        started = true;
        void activate(initial);
        return;
      }
      if (!activated || !canResize(phase)) return;
      if (resizeQueued) {
        resizeDirty = true;
        return;
      }
      resizeQueued = true;
      void sequence(async () => {
        if (!live || sleepPending.current) return;
        const viewport = bounds();
        const acknowledged = gate.begin(phase, viewport, window.devicePixelRatio);
        if (!acknowledged) return;
        await portal.resize(viewport);
        if (live) acknowledged();
      }).catch((error: unknown) => {
        if (live) notify(errorText(error), "error");
      }).finally(() => {
        resizeQueued = false;
        // 只补发在途期间收到的布局变化；单次失败不会启动循环。
        if (resizeDirty) {
          resizeDirty = false;
          schedule();
        }
      });
    }

    function schedule() {
      if (live && !frame) frame = window.requestAnimationFrame(sync);
    }
    function onDprChange() {
      dprQuery?.removeEventListener("change", onDprChange);
      dprQuery = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
      dprQuery.addEventListener("change", onDprChange);
      schedule();
    }
    viewportSync.current = (next) => {
      if (phase !== next) gate.reset();
      phase = next;
      schedule();
    };
    const observer = new ResizeObserver(schedule);
    observer.observe(element);
    observer.observe(document.documentElement);
    window.addEventListener("resize", schedule);
    window.visualViewport?.addEventListener("resize", schedule);
    onDprChange();
    return () => {
      live = false;
      viewportSync.current = null;
      window.cancelAnimationFrame(frame);
      window.removeEventListener("resize", schedule);
      window.visualViewport?.removeEventListener("resize", schedule);
      dprQuery?.removeEventListener("change", onDprChange);
      observer.disconnect();
      dialogs.disconnect();
    };
  }, [site, retryCount, latestStateRequest, refresh, sequence]);

  useLayoutEffect(() => {
    viewportSync.current?.(status);
  }, [status, retryCount]);

  function retry() {
    if (sleepPending.current || attempt.kind === "pending") return;
    setAttempt({ kind: "pending" });
    setRetryCount((value) => value + 1);
  }

  function toggleSleep() {
    if (status === "sleeping") { retry(); return; }
    if (sleepPending.current || attempt.kind === "pending") return;
    sleepPending.current = true;
    setSleepingRequest(true);
    void sequence(portal.sleep).then(refresh).catch((error: unknown) => {
      notify(errorText(error), "error");
    }).finally(() => {
      sleepPending.current = false;
      setSleepingRequest(false);
    });
  }

  return { node, ...current, status, busy: sleepingRequest || attempt.kind === "pending", toggleSleep, retry };
}
