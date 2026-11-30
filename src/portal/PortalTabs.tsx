// 职责：呈现预设和本机自定义网站入口，不自动打开任何网页。
// 输入：主窗口素材网状态、后端校验结果和用户显式选择。
// 输出：轻量右区标签、内联站点编辑和固定 YouTube 外开按钮。
import { useState, type FormEvent } from "react";
import { ExternalLink, Plus, Trash2, X } from "lucide-react";
import { errorText } from "../api/ipc";
import type { PortalSite } from "../types/generated/PortalSite";
import { portal } from "./ipc";
import { MAX_CUSTOM_SITES } from "./preferences";
import type { PortalWorkspace } from "./usePortalWorkspace";

export function PortalTabButtons({ workspace, menuOpen, onToggleMenu, onOpen }: {
  workspace: PortalWorkspace;
  menuOpen: boolean;
  onToggleMenu: () => void;
  onOpen: (site: PortalSite) => void;
}) {
  const { site, openTabs, closeTab, run } = workspace;
  return (
    <nav aria-label="在线素材网" className="flex min-w-0 max-w-[72%] shrink items-center gap-1">
      <div className="flex min-w-0 items-center gap-0.5 overflow-x-auto [scrollbar-width:thin]">
        {openTabs.map((entry) => (
          <span key={entry.id} className={`group flex shrink-0 items-center rounded ${site?.id === entry.id ? "bg-emerald-900/65 text-emerald-100" : "text-zinc-300 hover:bg-white/10"}`}>
            <button type="button" data-workspace-online={entry.id} aria-pressed={site?.id === entry.id} title={entry.name}
              className="max-w-32 truncate rounded px-1.5 py-1" onClick={() => onOpen(entry)}>{entry.name}</button>
            <button type="button" data-portal-close-tab={entry.id} aria-label={`关闭标签 ${entry.name}`} title="关闭标签"
              className="mr-0.5 rounded p-0.5 text-zinc-400 opacity-0 hover:bg-white/10 hover:text-zinc-100 focus:opacity-100 group-hover:opacity-100"
              onClick={() => closeTab(entry.id)}><X size={12} aria-hidden="true" /></button>
          </span>
        ))}
      </div>
      <button type="button" data-portal-site-menu aria-label="素材网目录" title="素材网目录" aria-expanded={menuOpen}
        onClick={onToggleMenu} className="flex shrink-0 items-center gap-0.5 rounded px-1.5 py-1 text-emerald-300 hover:bg-white/10">
        <Plus size={15} aria-hidden="true" /> 素材网
      </button>
      <button type="button" data-portal-youtube title="用系统浏览器打开 YouTube" onClick={() => run(portal.youtube)}
        className="flex shrink-0 items-center gap-1 rounded px-1.5 py-1 text-zinc-300 hover:bg-white/10">
        YouTube <ExternalLink size={11} aria-hidden="true" />
      </button>
    </nav>
  );
}

export function PortalSiteMenu({ workspace, editing, onEdit, onOpen, onClose }: {
  workspace: PortalWorkspace;
  editing: boolean;
  onEdit: () => void;
  onOpen: (site: PortalSite) => void;
  onClose: () => void;
}) {
  const { siteCatalog, openTabIds, customSites, removeSite } = workspace;
  return (
    <section data-portal-site-catalog aria-label="素材网站点目录" onKeyDown={(event) => { if (event.key === "Escape") onClose(); }}
      className="max-h-36 shrink-0 overflow-y-auto border-b border-emerald-900/50 bg-[#172321] px-3 py-2 text-xs">
      <div className="flex flex-wrap items-center justify-end gap-1">
        {siteCatalog.map((entry) => (
          <span key={entry.id} className="flex min-w-0 items-center rounded bg-white/5">
            <button type="button" data-portal-catalog-site={entry.id} title={entry.url} onClick={() => onOpen(entry)}
              className="max-w-40 truncate rounded px-2 py-1 text-zinc-200 hover:bg-white/10">
              {entry.name}{openTabIds.includes(entry.id) && <span className="ml-1 text-emerald-300">已添加</span>}
            </button>
            {entry.id.startsWith("custom-") && <button type="button" data-portal-remove-site={entry.id}
              aria-label={`移除站点 ${entry.name}`} title="移除自定义站点" onClick={() => removeSite(entry.id)}
              className="shrink-0 rounded p-1 text-zinc-400 hover:bg-white/10 hover:text-zinc-100"><Trash2 size={12} aria-hidden="true" /></button>}
          </span>
        ))}
        <button type="button" data-portal-add-site aria-label="添加 HTTPS 素材站" aria-expanded={editing}
          disabled={customSites.length >= MAX_CUSTOM_SITES} onClick={onEdit}
          className="rounded px-2 py-1 text-emerald-300 hover:bg-white/10 disabled:opacity-40">添加自定义站点</button>
        <button type="button" aria-label="关闭素材网目录" title="关闭素材网目录" onClick={onClose}
          className="rounded p-1 text-zinc-400 hover:bg-white/10"><X size={14} aria-hidden="true" /></button>
      </div>
    </section>
  );
}

export function PortalCustomSiteForm({ addSite, onClose }: {
  addSite: PortalWorkspace["addSite"];
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const data = new FormData(event.currentTarget);
    setBusy(true);
    setError(null);
    try {
      await addSite(String(data.get("site-name") ?? ""), String(data.get("site-url") ?? ""));
      onClose();
    } catch (cause) {
      setError(errorText(cause));
    } finally { setBusy(false); }
  }
  return (
    <form data-portal-custom-form aria-label="添加素材站" onSubmit={(event) => void submit(event)}
      onKeyDown={(event) => { if (!busy && event.key === "Escape") onClose(); }}
      className="flex shrink-0 flex-wrap items-end gap-2 border-b border-emerald-900/50 bg-[#172321] px-3 py-2 text-xs">
      <label className="grid gap-1">站点名称
        <input name="site-name" autoFocus required maxLength={48} className="rounded border border-white/15 bg-zinc-900 px-2 py-1" />
      </label>
      <label className="grid min-w-48 flex-1 gap-1">HTTPS 地址
        <input name="site-url" type="url" required maxLength={2048} placeholder="https://…" className="rounded border border-white/15 bg-zinc-900 px-2 py-1" />
      </label>
      <button type="submit" disabled={busy} className="rounded bg-emerald-800 px-2.5 py-1.5 hover:bg-emerald-700 disabled:opacity-40">保存站点</button>
      <button type="button" disabled={busy} onClick={onClose} className="rounded px-2.5 py-1.5 hover:bg-white/10">取消</button>
      {error && <p role="alert" className="basis-full text-red-200">{error}</p>}
    </form>
  );
}
