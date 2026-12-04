// 职责：展示 Rust 排序的浏览器标签与新建入口，不按站点折叠标签。
// 输入：工作区快照、激活 UUID 及显式标签操作。
// 输出：可滚动的纯网页标签行，关闭或新建由 Rust 决定后续活动页。
import { useLayoutEffect, useRef } from "react";
import { Folder, Globe, LayoutGrid, Moon, Plus, X } from "lucide-react";
import type { PortalWorkspace } from "./usePortalWorkspace";

export function PortalTabs({ workspace }: { workspace: PortalWorkspace }) {
  const active = workspace.view.active_tab_id;
  const current = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    current.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [active]);
  return (
    <nav data-portal-tabs aria-label="网页标签" className="flex h-10 min-w-0 shrink-0 items-end gap-1 border-b border-white/10 bg-[#17191b] px-2 text-xs">
      <button type="button" data-portal-return-library onClick={workspace.leave} title="返回素材库（Alt+L）"
        className="mb-1 flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded bg-[#293039] px-2 text-sky-100 hover:bg-[#35404d]">
        <Folder size={14} aria-hidden="true" /> 返回素材库
      </button>
      <div className="flex min-w-0 items-end gap-1 overflow-x-auto [scrollbar-width:thin]">
        {workspace.view.tabs.map((tab) => {
          const selected = tab.tab_id === active;
          const title = tab.kind === "start" ? "新标签页" : tab.title || tab.url || "网页";
          const Icon = tab.kind === "start" ? LayoutGrid : tab.suspended ? Moon : Globe;
          return (
            <div key={tab.tab_id} data-suspended={tab.suspended} onMouseDown={(event) => {
              if (event.button === 1) event.preventDefault();
            }} onAuxClick={(event) => {
              if (event.button !== 1) return;
              event.preventDefault();
              if (!workspace.busy) workspace.closeTab(tab.tab_id);
            }} className={`flex h-8 shrink-0 items-center rounded-t-lg border border-b-0 data-[suspended=true]:opacity-60 ${selected
              ? "border-white/10 bg-[#252b2c] text-emerald-100" : "border-transparent text-zinc-400 hover:bg-white/5"}`}>
              <button type="button" ref={selected ? current : undefined} data-workspace-online={tab.tab_id}
                aria-pressed={selected} title={`${title}${tab.suspended ? "（已挂起）" : ""}`}
                disabled={workspace.busy} onClick={() => workspace.selectTab(tab.tab_id)}
                className="flex h-full max-w-44 items-center gap-2 rounded-tl-lg px-2 outline-offset-[-2px]">
                <Icon size={13} aria-hidden="true" /><span className="truncate">{title}</span>
              </button>
              <button type="button" data-portal-close-tab={tab.tab_id} aria-label={`关闭标签：${title}`} title="关闭标签"
                disabled={workspace.busy} onClick={() => workspace.closeTab(tab.tab_id)}
                className="mr-1 rounded p-1 text-zinc-400 hover:bg-white/10 hover:text-zinc-100"><X size={12} /></button>
            </div>
          );
        })}
      </div>
      <button type="button" data-portal-new-tab aria-label="新建标签页" title="新建标签页" disabled={workspace.busy}
        className="mb-1 grid size-7 shrink-0 place-items-center rounded text-zinc-300 hover:bg-white/10" onClick={workspace.newTab}>
        <Plus size={16} />
      </button>
    </nav>
  );
}
