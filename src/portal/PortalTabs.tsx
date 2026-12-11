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
    <nav data-portal-tabs aria-label="网页标签" className="flex h-10 min-w-0 shrink-0 items-end gap-1 border-b border-line bg-ink-1 px-2 text-[12px]">
      <button type="button" data-portal-return-library onClick={workspace.leave} title="返回素材库（Alt+L）"
        className="mb-1.5 mr-1 flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-ctl border border-line-strong bg-white/[0.03] px-2.5 text-zinc-200 hover:border-line-hover hover:bg-white/[0.06] active:scale-[.97]">
        <Folder size={14} aria-hidden="true" className="text-sky-300" /> 返回素材库
      </button>
      <div className="flex min-w-0 items-end gap-0.5 overflow-x-auto [scrollbar-width:thin]">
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
            }} className={`group/tab flex h-8 shrink-0 items-center rounded-t-[8px] border border-b-0 transition-colors duration-150 ease-out-quint data-[suspended=true]:opacity-60 ${selected
              ? "border-line-strong bg-ink-2 text-zinc-100" : "border-transparent text-fg-muted hover:bg-white/[0.04] hover:text-zinc-200"}`}>
              <button type="button" ref={selected ? current : undefined} data-workspace-online={tab.tab_id}
                aria-pressed={selected} title={`${title}${tab.suspended ? "（已挂起）" : ""}`}
                disabled={workspace.busy} onClick={() => workspace.selectTab(tab.tab_id)}
                className="flex h-full max-w-44 items-center gap-2 rounded-tl-[8px] pl-2.5 pr-1.5 outline-offset-[-2px]">
                <Icon size={13} aria-hidden="true" className={selected ? "shrink-0 text-sky-300" : "shrink-0"} /><span className="truncate">{title}</span>
              </button>
              <button type="button" data-portal-close-tab={tab.tab_id} aria-label={`关闭标签：${title}`} title="关闭标签"
                disabled={workspace.busy} onClick={() => workspace.closeTab(tab.tab_id)}
                className={`mr-1 grid size-5 place-items-center rounded-[4px] text-fg-faint hover:bg-white/[0.08] hover:text-zinc-100 focus-visible:opacity-100 ${selected
                  ? "opacity-100" : "opacity-0 group-hover/tab:opacity-100"}`}><X size={12} /></button>
            </div>
          );
        })}
      </div>
      <button type="button" data-portal-new-tab aria-label="新建标签页" title="新建标签页" disabled={workspace.busy}
        className="mb-1.5 grid size-7 shrink-0 place-items-center rounded-ctl text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94] disabled:opacity-40" onClick={workspace.newTab}>
        <Plus size={16} />
      </button>
    </nav>
  );
}
