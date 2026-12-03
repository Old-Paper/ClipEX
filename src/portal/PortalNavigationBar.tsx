// 职责：显示活动标签的历史导航、地址栏和两个右侧入口。
// 输入：标签快照、当前页嗅探数量、抽屉和设置窗口的请求状态。
// 输出：显式导航或开关面板；表单不会触发系统浏览器导航。
import { useState } from "react";
import { ArrowLeft, ArrowRight, Globe, Radar, RotateCw, Settings } from "lucide-react";
import type { PortalWorkspace } from "./usePortalWorkspace";

const BUTTON = "grid size-7 shrink-0 place-items-center rounded text-zinc-300 hover:bg-white/10 disabled:opacity-35";

export function PortalNavigationBar({ workspace, count, snifferOpen, settingsRequested, toggleSniffer, toggleSettings }: {
  workspace: PortalWorkspace;
  count: number;
  snifferOpen: boolean;
  settingsRequested: boolean;
  toggleSniffer: () => void;
  toggleSettings: () => void;
}) {
  const tab = workspace.activeTab;
  const ready = !workspace.busy && tab?.kind === "web" && tab.status === "ready";
  return (
    <header data-portal-navigation className="flex min-w-0 shrink-0 items-center gap-1 border-b border-white/10 bg-[#252b2c] p-1.5 text-xs">
      <button type="button" aria-label="后退" title="后退" className={BUTTON} disabled={!ready || !tab.can_go_back}
        onClick={() => workspace.navigate("back")}><ArrowLeft size={15} /></button>
      <button type="button" aria-label="前进" title="前进" className={BUTTON} disabled={!ready || !tab.can_go_forward}
        onClick={() => workspace.navigate("forward")}><ArrowRight size={15} /></button>
      <button type="button" aria-label="刷新" title="刷新" className={BUTTON} disabled={!ready}
        onClick={() => workspace.navigate("reload")}><RotateCw size={15} /></button>
      <AddressBar key={`${tab?.tab_id}:${tab?.url}`} value={tab?.url ?? ""} busy={!tab || workspace.busy} go={workspace.go} />
      <button type="button" data-portal-sniffer-open aria-label={`素材嗅探（${count}）`} aria-expanded={snifferOpen} title="素材嗅探"
        onClick={toggleSniffer} className="flex h-7 shrink-0 items-center gap-1 rounded px-1.5 text-zinc-300 hover:bg-white/10 aria-expanded:bg-emerald-900/70">
        <Radar size={15} aria-hidden="true" /><span className="text-emerald-300">{count}</span>
      </button>
      <button type="button" data-portal-settings aria-label="浏览器设置" aria-haspopup="dialog" aria-expanded={settingsRequested}
        title="浏览器设置 · 返回本地素材库（Alt+L）" onClick={toggleSettings} className={BUTTON}><Settings size={15} /></button>
    </header>
  );
}

function AddressBar({ value, busy, go }: { value: string; busy: boolean; go: (url: string) => void }) {
  const [draft, setDraft] = useState(value);
  return (
    <form role="search" aria-label="浏览器地址栏" className="flex h-7 min-w-0 flex-1 items-center gap-2 rounded-md border border-white/10 bg-black/20 px-2 focus-within:border-emerald-600"
      onSubmit={(event) => { event.preventDefault(); if (!busy && draft.trim()) go(draft.trim()); }}>
      <Globe size={12} aria-hidden="true" className="shrink-0 text-zinc-400" />
      <input data-portal-url aria-label="网址" type="url" required value={draft} maxLength={4096} autoComplete="off" spellCheck={false}
        placeholder="输入完整网址" onChange={(event) => setDraft(event.currentTarget.value)}
        onFocus={(event) => event.currentTarget.select()} onKeyDown={(event) => { if (event.key === "Escape") setDraft(value); }}
        className="h-full min-w-0 flex-1 bg-transparent text-zinc-100 outline-none" />
    </form>
  );
}
