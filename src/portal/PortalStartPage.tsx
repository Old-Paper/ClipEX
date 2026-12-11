// 职责：提供完全本地渲染的新标签起始页；不预加载站点或远程图标。
// 输入：已配置的常用站点和显式导航回调。
// 输出：地址输入、常用站点按钮和固定的系统浏览器外开入口。
import { ArrowUpRight, ExternalLink, Globe } from "lucide-react";
import { portal } from "./ipc";
import type { PortalWorkspace } from "./usePortalWorkspace";

export function PortalStartPage({ workspace }: { workspace: PortalWorkspace }) {
  return (
    <section data-portal-start-page aria-labelledby="portal-start-title" className="h-full w-full overflow-auto bg-ink-0 bg-[radial-gradient(ellipse_70%_45%_at_50%_0%,oklch(0.74_0.135_252/0.08),transparent_70%)] px-6 py-10 text-zinc-100">
      <div className="mx-auto grid w-full max-w-2xl animate-rise-in gap-8 sm:pt-[9vh]">
        <header className="space-y-1.5 text-center">
          <p className="text-[11px] font-medium tracking-[0.14em] text-sky-300/90">ClipEX 素材浏览器</p>
          <h1 id="portal-start-title" className="text-2xl font-semibold tracking-tight">新标签页</h1>
        </header>
        <form className="group flex h-12 items-center gap-3 rounded-[12px] border border-line-strong bg-ink-2 pl-4 pr-1.5 shadow-float transition-[border-color,box-shadow] duration-200 ease-out-quint hover:border-line-hover focus-within:border-sky-400/60 focus-within:shadow-[0_0_0_4px_var(--color-accent-soft),0_10px_28px_-8px_rgb(0_0_0/0.65)]"
          onSubmit={(event) => {
            event.preventDefault();
            const url = String(new FormData(event.currentTarget).get("url") ?? "").trim();
            if (url && !workspace.busy) workspace.go(url);
          }}>
          <Globe size={17} aria-hidden="true" className="shrink-0 text-fg-faint transition-colors group-focus-within:text-sky-300" />
          <input name="url" type="url" aria-label="新标签页网址" required autoComplete="off" spellCheck={false}
            placeholder="输入完整网址，例如 https://…" maxLength={4096} className="min-w-0 flex-1 bg-transparent py-3 text-[13px] outline-none" />
          <button type="submit" disabled={workspace.busy} title="打开网址" aria-label="打开网址"
            className="grid size-9 shrink-0 place-items-center rounded-[9px] bg-sky-500 text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.94] disabled:opacity-40"><ArrowUpRight size={16} /></button>
        </form>
        <div className="space-y-3">
          <h2 className="text-[11px] font-medium tracking-wide text-fg-faint">常用站点</h2>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(min(9rem,100%),1fr))] gap-2">
            {workspace.siteCatalog.map((site) => (
              <button key={site.id} type="button" data-portal-catalog-site={site.id} title={site.url} disabled={workspace.busy}
                onClick={() => workspace.go(site.url, site.id)}
                className="group flex items-center gap-2.5 rounded-card border border-line bg-ink-1 p-2.5 text-left transition-[border-color,background-color,translate] duration-200 ease-out-quint hover:-translate-y-px hover:border-line-hover hover:bg-ink-2 active:translate-y-0 disabled:opacity-40">
                <span aria-hidden="true" className="grid size-8 shrink-0 place-items-center rounded-ctl bg-accent-soft text-[13px] font-semibold text-sky-200 transition-colors group-hover:bg-sky-500/25">{Array.from(site.name)[0]}</span>
                <span className="truncate text-[13px] text-zinc-200">{site.name}</span>
              </button>
            ))}
          </div>
        </div>
        <button type="button" data-portal-youtube title="使用系统浏览器打开 YouTube" onClick={() => workspace.run(portal.youtube)}
          className="mx-auto flex w-fit items-center gap-1 rounded-ctl px-2 py-1 text-[12px] text-fg-muted hover:bg-white/[0.04] hover:text-zinc-200">在系统浏览器打开 YouTube <ExternalLink size={12} /></button>
      </div>
    </section>
  );
}
