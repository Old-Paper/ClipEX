// 职责：用最新原生布局 ACK 决定何时揭开右侧抽屉或主窗设置。
// 输入：当前 Rust 标签、实时正文几何、遮挡请求及 DPR 变化。
// 输出：视口引用、可交互边栏/模态许可及失败后重试入口。
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { portal } from "./ipc";
import { createLayoutBarrier } from "./layoutBarrier";
import type { PortalWorkspace } from "./usePortalWorkspace";
import { EMPTY_VIEWPORT, hasArea, nextLayoutSeq, viewportBounds, viewportState } from "./viewportRules";

type Drawer = "archive" | "sniffer" | null;

export function useNativeViewport(workspace: PortalWorkspace, drawer: Drawer, settingsRequested: boolean) {
  const { view, activeTab, busy, opened, retry, layoutRevision } = workspace;
  const { workspace_epoch: epoch } = view;
  const tabId = activeTab?.tab_id ?? null;
  const web = activeTab?.kind === "web";
  const node = useRef<HTMLDivElement>(null);
  const [attempt, advance] = useState(0);
  const current = viewportState(view, tabId, busy);
  const status = view.status;
  const intent = useMemo(() => ({}), [opened, epoch, tabId, web, status, drawer, settingsRequested, attempt, layoutRevision]);
  const [result, setResult] = useState<{ intent: object; error: string | null } | null>(null);
  const key = JSON.stringify([epoch, tabId, drawer, settingsRequested, attempt]);
  const localOnly = Boolean(epoch) && (!tabId || !web);

  useLayoutEffect(() => {
    const element = node.current;
    if (!opened || !epoch || !tabId || !web || !element) return;
    const barrier = createLayoutBarrier();
    let live = true;
    let failed = false;
    let frame = 0;
    let dprQuery: MediaQueryList | null = null;
    let lastBounds = "";
    let dpr = window.devicePixelRatio;

    function bounds() {
      if (!element?.isConnected) return EMPTY_VIEWPORT;
      const { x, y, width, height } = element.getBoundingClientRect();
      return viewportBounds({ x, y, width, height }, settingsRequested || document.querySelector("dialog:modal") !== null);
    }

    function sync() {
      frame = 0;
      if (!live || failed) return;
      const viewport = bounds();
      const geometry = `${viewport.x},${viewport.y},${viewport.width},${viewport.height}@${window.devicePixelRatio}`;
      if (geometry === lastBounds) return;
      lastBounds = geometry;
      const request = { epoch, tabId: tabId!, layoutSeq: nextLayoutSeq(), key, hidden: !hasArea(viewport) };
      barrier.begin(request);
      setResult(null);
      void portal.resize(epoch, request.tabId, request.layoutSeq, viewport, request.hidden).then((ack) => {
        if (!live || !barrier.isCurrent(request)) return;
        const actual = bounds();
        if (`${actual.x},${actual.y},${actual.width},${actual.height}@${window.devicePixelRatio}` !== geometry) {
          sync();
          return;
        }
        if (!barrier.acknowledge(request, ack)) throw new Error("未收到当前浏览器布局的确认。");
        if (barrier.ready(epoch, request.tabId, key)) setResult({ intent, error: null });
      }).catch((error: unknown) => {
        if (!live || !barrier.isCurrent(request)) return;
        failed = true;
        barrier.invalidate();
        setResult({ intent, error: errorText(error) });
        // Failure must not leave earlier native geometry visible; never reveal on this fallback.
        void portal.resize(epoch, request.tabId, nextLayoutSeq(), EMPTY_VIEWPORT, true).catch(() => {});
      });
    }

    function schedule() {
      if (live && !frame) frame = window.requestAnimationFrame(sync);
    }
    function watchDpr() {
      dprQuery?.removeEventListener("change", onDprChange);
      dprQuery = window.matchMedia(`(resolution: ${dpr}dppx)`);
      dprQuery.addEventListener("change", onDprChange);
    }
    function onDprChange() {
      dpr = window.devicePixelRatio;
      watchDpr();
      schedule();
    }
    let modal = document.querySelector("dialog:modal") !== null;
    const dialogs = new MutationObserver(() => {
      const next = document.querySelector("dialog:modal") !== null;
      if (next === modal) return;
      modal = next;
      sync();
    });
    const observer = new ResizeObserver(schedule);
    observer.observe(element);
    observer.observe(document.documentElement);
    dialogs.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["open"] });
    window.addEventListener("resize", schedule);
    window.addEventListener("scroll", schedule, true);
    window.visualViewport?.addEventListener("resize", schedule);
    window.visualViewport?.addEventListener("scroll", schedule);
    watchDpr();
    // The flex sibling has reserved its width in this commit. Measure before allowing interaction.
    sync();
    return () => {
      live = false;
      barrier.invalidate();
      window.cancelAnimationFrame(frame);
      window.removeEventListener("resize", schedule);
      window.removeEventListener("scroll", schedule, true);
      window.visualViewport?.removeEventListener("resize", schedule);
      window.visualViewport?.removeEventListener("scroll", schedule);
      dprQuery?.removeEventListener("change", onDprChange);
      dialogs.disconnect();
      observer.disconnect();
    };
  }, [opened, epoch, tabId, web, key, settingsRequested, intent]);

  const layoutError = result?.intent === intent ? result.error : null;
  const ready = opened && (localOnly || (result?.intent === intent && !layoutError));
  return {
    node, ...current, retry, layoutError,
    retryLayout: () => advance((n) => n + 1),
    drawerReady: drawer !== null && ready,
    settingsReady: settingsRequested && ready,
  };
}
