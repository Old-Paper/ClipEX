// 职责：布局浏览器双行顶栏、起始页与原生正文，按几何确认交接面板。
// 输入：Rust 活动标签快照、当前本地库选择、嗅探页和已确认的直下目标。
// 输出：不覆盖原生网页的互斥抽屉、设置对话框及加载诊断。
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { SnifferDrawer } from "../browser/sniffer/SnifferDrawer";
import { useSniffer } from "../browser/sniffer/useSniffer";
import { useSnifferTarget } from "../browser/sniffer/useSnifferTarget";
import type { Library } from "../hooks/useLibrary";
import { selectDirectTarget } from "./directTarget";
import { PortalBrowserSettings } from "./PortalBrowserSettings";
import { destinationName } from "./PortalDestinationPicker";
import { PortalDrawer } from "./PortalDrawer";
import { PortalNavigationBar } from "./PortalNavigationBar";
import { PortalStartPage } from "./PortalStartPage";
import { PortalStatusOverlay } from "./PortalStatusOverlay";
import { PortalTabs } from "./PortalTabs";
import { useNativeViewport } from "./useNativeViewport";
import type { PortalWorkspace } from "./usePortalWorkspace";

export function PortalWorkspacePane({ workspace, lib, openNetworkSettings }: {
  workspace: PortalWorkspace; lib: Library; openNetworkSettings: () => void;
}) {
  const [settingsRequested, setSettingsRequested] = useState<"browser" | "network" | null>(null);
  const [snifferOpen, setSnifferOpen] = useState(false);
  const drawer = workspace.drawerOpen ? "archive" : snifferOpen ? "sniffer" : null;
  const viewport = useNativeViewport(workspace, drawer, settingsRequested !== null);
  useLayoutEffect(() => {
    if (settingsRequested === "network" && viewport.settingsReady) {
      setSettingsRequested(null);
      openNetworkSettings();
    }
  }, [settingsRequested, viewport.settingsReady, openNetworkSettings]);
  const active = workspace.activeTab;
  const webId = active?.kind === "web" ? active.tab_id : null;
  const ready = !!webId && viewport.status === "ready";
  const root = lib.activeRoot?.root_id;
  const target = useMemo(() => selectDirectTarget(root, lib.folderRelPath, workspace.directDefaults),
    [root, lib.folderRelPath, workspace.directDefaults]);
  const { confirmedTarget, targetRev, targetError } = useSnifferTarget(workspace.view.workspace_epoch, webId, target, ready);
  const sniffer = useSniffer(ready ? webId : null, confirmedTarget, targetRev);
  const page = ready && sniffer.page?.tab_id === webId ? sniffer.page : null;
  const targetName = target ? `保存到 ${destinationName(lib.roots, target)}` : "请先选择本地素材库。";
  const panel = useRef<HTMLDivElement>(null);
  const main = useRef<HTMLElement>(null);
  const previousDrawer = useRef<typeof drawer>(null);

  useEffect(() => { if (workspace.drawerOpen) setSnifferOpen(false); }, [workspace.drawerOpen]);
  useLayoutEffect(() => {
    if (drawer && viewport.drawerReady && !settingsRequested && previousDrawer.current !== drawer) {
      panel.current?.focus({ preventScroll: true });
      previousDrawer.current = drawer;
    } else if (!drawer && previousDrawer.current) {
      const trigger = previousDrawer.current === "sniffer" ? "[data-portal-sniffer-open]" : "[data-portal-settings]";
      main.current?.querySelector<HTMLButtonElement>(trigger)?.focus({ preventScroll: true });
      previousDrawer.current = null;
    }
  }, [drawer, viewport.drawerReady, settingsRequested]);

  function closeDrawer() {
    setSnifferOpen(false);
    workspace.setDrawerOpen(false);
  }
  return (
    <main ref={main} data-workspace-online-viewport={active?.tab_id ?? ""} aria-label="素材浏览器工作区"
      className="flex min-h-0 min-w-0 flex-1 flex-col" onKeyDown={(event) => {
        if (event.key === "Escape" && !event.defaultPrevented && !settingsRequested && drawer) closeDrawer();
      }}>
      <PortalTabs workspace={workspace} />
      <PortalNavigationBar workspace={workspace} count={page?.items.length ?? 0} snifferOpen={drawer === "sniffer"}
        settingsRequested={settingsRequested === "browser"} toggleSettings={() => setSettingsRequested((open) => open === "browser" ? null : "browser")}
        toggleSniffer={() => { setSnifferOpen(drawer !== "sniffer"); workspace.setDrawerOpen(false); }} />
      {viewport.layoutError && <div role="alert" className="flex shrink-0 flex-wrap items-center gap-2 border-b border-amber-400/15 bg-amber-500/10 px-3 py-1.5 text-[12px] text-amber-100">
        {viewport.layoutError}<button type="button" onClick={viewport.retryLayout} className="underline underline-offset-2 hover:text-white">重试窗口布局</button>
        {(settingsRequested || drawer) && <button type="button" className="underline underline-offset-2 hover:text-white"
          onClick={() => { setSettingsRequested(null); closeDrawer(); }}>取消面板</button>}
      </div>}
      <div className="flex min-h-0 min-w-0 flex-1 overflow-hidden">
        <div ref={viewport.node} data-portal-native-viewport data-portal-status={viewport.status}
          className="grid min-h-0 min-w-0 flex-1 place-items-center overflow-hidden bg-ink-0 text-[13px] text-fg-muted">
          {active?.kind === "start" ? <PortalStartPage key={active.tab_id} workspace={workspace} />
            : viewport.status === "sleeping" ? <button type="button" data-portal-retry disabled={workspace.busy} onClick={viewport.retry}
              className="h-8 rounded-ctl bg-sky-500 px-3 text-[12px] font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97] disabled:opacity-40">唤醒网页</button>
              : <PortalStatusOverlay status={viewport.status} diagnostic={viewport.diagnostic} guardProcess={viewport.guardProcess}
                 retry={viewport.retry} openNetworkSettings={() => setSettingsRequested("network")} />}
        </div>
        {/* Sibling of the measured viewport: slide is transform-only (no layout shift) and starts after the ACK reveal. */}
        {drawer && <div tabIndex={viewport.drawerReady ? -1 : undefined} ref={panel} data-portal-drawer-slot
          aria-hidden={!viewport.drawerReady} {...(viewport.drawerReady ? {} : { inert: "" })}
          style={{ visibility: viewport.drawerReady ? "visible" : "hidden" }}
          className={`flex min-h-0 w-[min(340px,48%)] shrink-0 outline-offset-[-2px] [&>aside]:w-full ${
            viewport.drawerReady ? "animate-[clipex-drawer-in_260ms_var(--ease-out-quint)]" : ""}`}>
          {drawer === "archive" ? <PortalDrawer workspace={workspace} lib={lib} />
            : <SnifferDrawer state={sniffer} page={page} destination={confirmedTarget}
              targetName={targetName} targetError={targetError} close={closeDrawer} />}
        </div>}
      </div>
      {settingsRequested === "browser" && viewport.settingsReady && <PortalBrowserSettings workspace={workspace} lib={lib}
        close={() => setSettingsRequested(null)} openQueue={() => { setSnifferOpen(false); workspace.setDrawerOpen(true); }}
        clearPage={() => { if (page) sniffer.clear(page.epoch); }} clearEnabled={!!page && !sniffer.clearing} />}
    </main>
  );
}
