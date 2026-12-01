// 职责：将原生网页视口与主窗口工具条、归档和嗅探抽屉分开布局。
// 输入：已选站点、用户下载队列、活动库内目录和原生导航状态。
// 输出：可测量的内容矩形、不覆盖网页的抽屉及休眠状态。
import { useMemo, useState } from "react";
import { ArrowLeft, ArrowRight, Download, Folder, LockKeyhole, Moon, Radar, RotateCw, X } from "lucide-react";
import { SnifferDrawer } from "../browser/sniffer/SnifferDrawer";
import { useSniffer } from "../browser/sniffer/useSniffer";
import { useSnifferTarget } from "../browser/sniffer/useSnifferTarget";
import type { Library } from "../hooks/useLibrary";
import type { PortalSite } from "../types/generated/PortalSite";
import { portal } from "./ipc";
import { destinationName } from "./PortalDestinationPicker";
import { PortalFilingControls } from "./PortalFilingControls";
import { PortalDrawer } from "./PortalDrawer";
import { PortalStatusOverlay } from "./PortalStatusOverlay";
import { useNativeViewport } from "./useNativeViewport";
import type { PortalWorkspace } from "./usePortalWorkspace";

const ICON_BUTTON = "grid size-7 shrink-0 place-items-center rounded text-zinc-300 hover:bg-white/10 disabled:opacity-35";

export function PortalWorkspacePane({ site, workspace, lib, onClose }: {
  site: PortalSite;
  workspace: PortalWorkspace;
  lib: Library;
  onClose: () => void;
}) {
  const viewport = useNativeViewport(site, workspace);
  const { mode, chooseMode, view, includeWebTags, chooseWebTags, includeCertificate, chooseCertificate, run, drawerOpen, setDrawerOpen } = workspace;
  const [picking, setPicking] = useState(false);
  const [snifferOpen, setSnifferOpen] = useState(false);
  const url = view.tabs.find(({ id }) => id === site.id)?.url ?? site.url;
  const secure = url.startsWith("https:");
  const navigable = viewport.status === "ready";
  const sleeping = viewport.status === "sleeping";
  const activeRootId = lib.activeRoot?.root_id;
  const { folderRelPath } = lib;
  const target = useMemo(() => activeRootId ? { root_id: activeRootId, rel_dir: folderRelPath ?? "" } : null,
    [activeRootId, folderRelPath]);
  const { confirmedTarget, targetError } = useSnifferTarget(target, navigable, workspace.sequence);
  const sniffer = useSniffer(navigable, confirmedTarget);
  const snifferPage = navigable ? sniffer.page : null;
  const showSniffer = snifferOpen && !drawerOpen;
  const targetName = target ? `保存到 ${destinationName(lib.roots, target)}` : "请先选择本地素材库。";

  function navigate(action: "back" | "forward" | "reload") {
    if (snifferPage) sniffer.cancelWaiting(snifferPage.epoch);
    run(() => portal.navigate(action));
  }

  return (
    <main data-workspace-online-viewport={site.id} aria-label={`${site.name} 素材网工作区`} className="flex min-h-0 flex-1 flex-col">
      <header className="flex min-h-10 shrink-0 items-center gap-1 border-b border-white/10 bg-[#1c2122] px-2 text-xs">
        <button type="button" aria-label="后退" title="后退" className={ICON_BUTTON} disabled={!navigable} onClick={() => navigate("back")}><ArrowLeft size={15} aria-hidden="true" /></button>
        <button type="button" aria-label="前进" title="前进" className={ICON_BUTTON} disabled={!navigable} onClick={() => navigate("forward")}><ArrowRight size={15} aria-hidden="true" /></button>
        <button type="button" aria-label="刷新" title="刷新" className={ICON_BUTTON} disabled={!navigable} onClick={() => navigate("reload")}><RotateCw size={14} aria-hidden="true" /></button>
        <div className="flex min-w-0 flex-1 items-center gap-1.5 rounded bg-black/20 px-2 py-1" title={url}>
          {secure && <LockKeyhole size={12} className="shrink-0 text-emerald-300" aria-label="HTTPS" />}
          <strong className="max-w-[40%] shrink-0 truncate font-medium text-emerald-100">{site.name}</strong>
          <span data-portal-url className="truncate text-zinc-400">{url}</span>
        </div>
        {site.id === "pixabay" && (
          <select data-portal-pixabay-language aria-label="Pixabay 新标签语言" title="仅影响新打开的 Pixabay 标签"
            value={workspace.pixabayLanguage}
            onChange={(event) => workspace.choosePixabayLanguage(event.currentTarget.value === "zh" ? "zh" : "en")}
            className="shrink-0 rounded border border-white/10 bg-[#24282a] px-1.5 py-1 text-zinc-200">
            <option value="en">English</option>
            <option value="zh">中文</option>
          </select>
        )}
        <select data-portal-mode aria-label="下载处理模式" title="下载处理模式" value={mode}
          onChange={(event) => chooseMode(event.target.value === "silent" ? "silent" : "archive")}
          className="shrink-0 rounded border border-white/10 bg-[#24282a] px-1.5 py-1 text-zinc-200">
          <option value="archive">下载后归档</option>
          <option value="silent">静默直存</option>
        </select>
        <button type="button" data-portal-default-destination aria-label="最近归档目录" aria-expanded={picking} title="各素材类型的最近归档目录"
          onClick={() => setPicking((value) => !value)} className="flex max-w-36 shrink-0 items-center gap-1 rounded px-1.5 py-1 hover:bg-white/10">
          <Folder size={14} className="shrink-0 text-emerald-300" aria-hidden="true" /> <span className="hidden truncate md:inline">归档目录</span>
        </button>
        <label className="flex shrink-0 items-center gap-1 whitespace-nowrap px-1 text-zinc-300" title="自动附上网页标签，归档前可移除">
          <input type="checkbox" data-portal-web-tags checked={includeWebTags} onChange={(event) => chooseWebTags(event.currentTarget.checked)} className="accent-emerald-500" />网页标签
        </label>
        <label className="flex shrink-0 items-center gap-1 whitespace-nowrap px-1 text-zinc-300" title="有证书时随素材保存">
          <input type="checkbox" data-portal-certificates checked={includeCertificate} onChange={(event) => chooseCertificate(event.currentTarget.checked)} className="accent-emerald-500" />证书
        </label>
        <button type="button" data-portal-sniffer-open aria-label={`素材嗅探（${snifferPage?.items.length ?? 0}）`} aria-expanded={showSniffer} title="素材嗅探"
          onClick={() => { setSnifferOpen(!showSniffer); setDrawerOpen(false); }}
          className="flex shrink-0 items-center gap-1 rounded px-1.5 py-1 hover:bg-white/10 aria-expanded:bg-emerald-900/70">
          <Radar size={15} aria-hidden="true" /> <span className="text-emerald-300">{snifferPage?.items.length ?? 0}</span>
        </button>
        <button type="button" data-portal-open-drawer aria-label="下载归档抽屉" aria-expanded={drawerOpen} title="下载归档抽屉"
          onClick={() => { setDrawerOpen(!drawerOpen); setSnifferOpen(false); }} className="flex shrink-0 items-center gap-1 rounded px-1.5 py-1 hover:bg-white/10">
          <Download size={14} aria-hidden="true" /> <span className="text-emerald-300">{view.queue.length}</span>
        </button>
        <button type="button" data-portal-sleep aria-label={sleeping ? "唤醒素材网" : "休眠素材网"} title={sleeping ? "唤醒素材网" : "休眠素材网"}
          disabled={viewport.busy || viewport.status === "guard_paused"} onClick={viewport.toggleSleep}
          className="flex shrink-0 items-center gap-1 rounded px-1.5 py-1 hover:bg-white/10 disabled:opacity-35">
          <Moon size={14} aria-hidden="true" /> <span>{sleeping ? "唤醒" : "休眠释放内存"}</span>
        </button>
        <button type="button" aria-label="返回本地素材库" title="返回本地素材库" className={ICON_BUTTON} onClick={onClose}><X size={15} aria-hidden="true" /></button>
      </header>
      {picking && <PortalFilingControls key={lib.scopeEpoch} workspace={workspace} roots={lib.roots} />}
      <div className="flex min-h-0 flex-1">
        <div ref={viewport.node} data-portal-native-viewport data-portal-status={viewport.status}
          className="grid min-h-0 min-w-0 flex-1 place-items-center overflow-hidden bg-[#15191a] text-sm text-zinc-400">
          <PortalStatusOverlay status={viewport.status} diagnostic={viewport.diagnostic}
            guardProcess={viewport.guardProcess} retry={viewport.retry} />
        </div>
        {drawerOpen && <PortalDrawer workspace={workspace} lib={lib} />}
        {showSniffer && <SnifferDrawer state={sniffer} page={snifferPage} destination={confirmedTarget}
          targetName={targetName} targetError={targetError} close={() => setSnifferOpen(false)} />}
      </div>
    </main>
  );
}
