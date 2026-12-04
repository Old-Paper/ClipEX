// 职责：发送按 Rust 快照定位的标签命令，并在离开浏览器时立即释放。
// 输入：主窗口切换、用户标签操作、当前工作区 epoch 与归档设置握手。
// 输出：工作区开关及有序操作；不镜像 Rust 的标签/LRU 状态。
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { notify } from "../lib/notice";
import type { PortalNavigation } from "../types/generated/PortalNavigation";
import type { PortalWorkspaceView } from "../types/generated/PortalWorkspaceView";
import { portal } from "./ipc";
import { EMPTY_VIEWPORT, nextLayoutSeq } from "./viewportRules";
import { handoffViewport, needsTabActivation, RESET_VIEWPORT } from "./viewportHandoff";

type Read = () => Promise<PortalWorkspaceView>;
type Ownership = { open: boolean };
const report = (error: unknown) => notify(errorText(error), "error");
const stale = (error: unknown) => typeof error === "object" && error !== null && "code" in error && error.code === "portal_stale";

export function useBrowserTabs(
  view: PortalWorkspaceView, currentSnapshot: () => PortalWorkspaceView, refresh: Read, applySettings: () => Promise<void>,
) {
  const [opened, setOpened] = useState(false);
  const [busy, setBusy] = useState(false);
  const [layoutRevision, remeasure] = useState(0);
  const [commandError, setCommandError] = useState<string | null>(null);
  const owner = useRef<Ownership>({ open: false });
  const pending = useRef(false);
  const ordered = useRef(Promise.resolve());
  const lastTab = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (opened && view.active_tab_id) lastTab.current = view.active_tab_id;
  }, [opened, view]);

  const sequence = useCallback(<T,>(operation: () => Promise<T>) => {
    const result = ordered.current.then(operation);
    ordered.current = result.then(() => {}, () => {});
    return result;
  }, []);

  const leave = useCallback(() => {
    if (!owner.current.open) return;
    owner.current = { open: false };
    pending.current = false;
    setOpened(false);
    setBusy(false);
    const { workspace_epoch: epoch, active_tab_id: activeTabId } = currentSnapshot();
    if (activeTabId) lastTab.current = activeTabId;
    // Dispatch before waiting for prior settings/navigation IPC. Epoch invalidation makes late commands inert.
    const immediate = epoch ? portal.sleep(epoch) : Promise.resolve();
    const released = immediate.catch((error: unknown) => { if (!stale(error)) report(error); });
    void sequence(async () => {
      await released;
      const latest = await refresh();
      // If a previously unknown epoch had acquired an active tab, release that epoch too, before re-entry.
      if (latest.active_tab_id) await portal.sleep(latest.workspace_epoch).catch((error: unknown) => {
        if (!stale(error)) throw error;
      });
      await refresh();
    }).catch(report);
  }, [currentSnapshot, refresh, sequence]);

  const lifetime = useRef(0);
  useLayoutEffect(() => {
    const mounted = ++lifetime.current;
    // StrictMode's synchronous cleanup/setup is not a real departure.
    return () => queueMicrotask(() => { if (lifetime.current === mounted) leave(); });
  }, [leave]);

  function run(operation: (current: PortalWorkspaceView, owned: () => boolean) => Promise<unknown>) {
    const token = owner.current;
    if (!token.open || pending.current) return;
    pending.current = true;
    setBusy(true);
    setCommandError(null);
    const owned = () => owner.current === token;
    void sequence(async () => {
      if (!owned()) return;
      const current = await refresh();
      if (!owned()) return;
      let reset = false;
      try { reset = (await operation(current, owned)) === RESET_VIEWPORT; }
      finally {
        try { if (owned()) await refresh(); }
        finally { if (reset && owned()) remeasure((n) => n + 1); }
      }
    }).catch((error: unknown) => {
      if (!owned()) return;
      setCommandError(errorText(error));
      report(error);
    }).finally(() => {
      if (!owned()) return;
      pending.current = false;
      setBusy(false);
    });
  }

  function restore(current: PortalWorkspaceView, retry: boolean) {
    const tabId = current.active_tab_id ?? lastTab.current ?? current.tabs[current.tabs.length - 1]?.tab_id;
    if (tabId && current.tabs.some((tab) => tab.tab_id === tabId)) {
      return handoffViewport((viewport) => portal.activate(current.workspace_epoch, tabId, viewport, retry));
    }
    return portal.newTab(current.workspace_epoch);
  }

  function enter() {
    if (owner.current.open) return;
    owner.current = { open: true };
    setOpened(true);
    run(async (current, owned) => {
      await applySettings();
      if (owned()) return restore(current, false);
    });
  }

  function withActive(operation: (epoch: string, tabId: string) => Promise<unknown>) {
    const clicked = view.active_tab_id;
    run((current) => {
      if (!clicked || current.active_tab_id !== clicked || current.workspace_epoch !== view.workspace_epoch) return Promise.resolve();
      return operation(current.workspace_epoch, clicked);
    });
  }

  return {
    opened, enter, leave, busy, commandError, sequence, layoutRevision,
    activeTab: view.tabs.find(({ tab_id }) => tab_id === view.active_tab_id) ?? null,
    newTab: () => run((current) => portal.newTab(current.workspace_epoch)),
    selectTab: (tabId: string) => {
      if (needsTabActivation(view, tabId)) run(async (current) => {
        if (needsTabActivation(current, tabId)) {
          return handoffViewport((viewport) => portal.activate(current.workspace_epoch, tabId, viewport, false));
        }
      });
    },
    closeTab: (tabId: string) => run(async (current, owned) => {
      const epoch = current.workspace_epoch;
      // Forget may select a successor using the previous native geometry. Zero it first.
      if (current.active_tab_id === tabId) {
        const seq = nextLayoutSeq();
        const ack = await portal.resize(epoch, tabId, seq, EMPTY_VIEWPORT, true);
        if (ack.visible || ack.tab_id !== tabId || ack.layout_seq !== seq) throw new Error("未能隐藏当前网页，未关闭标签。");
      }
      if (owned()) await portal.forget(epoch, tabId);
    }),
    go: (url: string, siteId: string | null = null) => {
      if (url.trim()) withActive((epoch, tabId) => handoffViewport((viewport) => portal.go(epoch, tabId, url.trim(), siteId, viewport)));
    },
    navigate: (action: PortalNavigation) => withActive((epoch, tabId) => portal.navigate(epoch, tabId, action)),
    retry: () => run((current) => restore(current, true)),
    suspendBackground: () => run((current) => portal.suspendBackground(current.workspace_epoch)),
  };
}
