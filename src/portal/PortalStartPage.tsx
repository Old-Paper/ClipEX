// 职责：提供完全本地渲染的新标签起始页；不预加载站点或远程图标。
// 输入：已配置的常用站点和显式导航回调。
// 输出：地址输入、常用站点按钮和固定的系统浏览器外开入口。
import { ArrowUpRight, ExternalLink, Globe } from "lucide-react";
import { portal } from "./ipc";
import type { PortalWorkspace } from "./usePortalWorkspace";

export function PortalStartPage({ workspace }: { workspace: PortalWorkspace }) {
  return (
    <section data-portal-start-page aria-labelledby="portal-start-title" className="h-full w-full overflow-auto bg-[#15191a] px-5 py-10 text-zinc-100">
      <div className="mx-auto grid w-full max-w-3xl gap-6 sm:pt-[5vh]">
        <header className="space-y-1">
          <p className="text-xs font-medium tracking-wide text-emerald-300">ClipEX 素材浏览器</p>
          <h1 id="portal-start-title" className="text-2xl font-semibold">新标签页</h1>
        </header>
        <form className="flex items-center gap-2 rounded-xl border border-white/15 bg-[#222829] px-3 focus-within:border-emerald-500/70"
          onSubmit={(event) => {
            event.preventDefault();
            const url = String(new FormData(event.currentTarget).get("url") ?? "").trim();
            if (url && !workspace.busy) workspace.go(url);
          }}>
          <Globe size={17} aria-hidden="true" className="text-zinc-400" />
          <input name="url" type="url" aria-label="新标签页网址" required autoComplete="off" spellCheck={false}
            placeholder="输入完整网址，例如 https://…" maxLength={4096} className="min-w-0 flex-1 bg-transparent py-3 outline-none" />
          <button type="submit" disabled={workspace.busy} title="打开网址" aria-label="打开网址"
            className="rounded p-1.5 text-emerald-200 hover:bg-white/10"><ArrowUpRight size={16} /></button>
        </form>
        <div className="space-y-3">
          <h2 className="text-xs font-medium text-zinc-400">常用站点</h2>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(min(9rem,100%),1fr))] gap-2">
            {workspace.siteCatalog.map((site) => (
              <button key={site.id} type="button" data-portal-catalog-site={site.id} title={site.url} disabled={workspace.busy}
                onClick={() => workspace.go(site.url, site.id)}
                className="flex items-center gap-2 rounded-lg border border-white/10 bg-white/[0.025] p-3 text-left hover:border-emerald-700 hover:bg-emerald-900/20">
                <span aria-hidden="true" className="grid size-7 shrink-0 place-items-center rounded bg-emerald-900/40 text-emerald-200">{Array.from(site.name)[0]}</span>
                <span className="truncate text-sm">{site.name}</span>
              </button>
            ))}
          </div>
        </div>
        <button type="button" data-portal-youtube title="使用系统浏览器打开 YouTube" onClick={() => workspace.run(portal.youtube)}
          className="flex w-fit items-center gap-1 text-xs text-zinc-400 hover:text-zinc-200">在系统浏览器打开 YouTube <ExternalLink size={12} /></button>
      </div>
    </section>
  );
}
