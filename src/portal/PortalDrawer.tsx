// 职责：呈现不会覆盖原生子 WebView 的下载归档抽屉。
// 输入：下载队列、挂载库、目录记忆和全局标签字典。
// 输出：逐项归档／丢弃以及按默认规则归档全部下载。
import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { errorText, listTags } from "../api/ipc";
import type { Library } from "../hooks/useLibrary";
import type { PortalArchiveRequest } from "../types/generated/PortalArchiveRequest";
import type { PortalDownloadView } from "../types/generated/PortalDownloadView";
import { portal } from "./ipc";
import { PortalDownloadCard } from "./PortalDownloadCard";
import type { PortalWorkspace } from "./usePortalWorkspace";

export function PortalDrawer({ workspace, lib }: { workspace: PortalWorkspace; lib: Library }) {
  const { view, routingRootId, directoryMemory, memoryError, includeWebTags, includeCertificate,
    refreshMemory, setDrawerOpen, sequence, refresh } = workspace;
  const [tags, setTags] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const locked = useRef(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    void listTags().then((list) => { if (current) setTags(list.map(({ tag }) => tag)); }).catch(() => {});
    return () => { current = false; };
  }, [lib.tags]);

  async function perform(operation: () => Promise<void>) {
    if (locked.current) throw new Error("正在处理下载，请稍后再试。");
    locked.current = true;
    setBusy(true);
    setError(null);
    try {
      await sequence(operation);
      await refresh().catch((error: unknown) => setError(errorText(error)));
    } finally { locked.current = false; setBusy(false); }
  }

  async function archiveItem(request: PortalArchiveRequest, remember: boolean) {
    await perform(() => {
      if (lib.readScope().scopeEpoch !== lib.scopeEpoch) throw new Error("当前素材库已切换，请重新选择目录。");
      return portal.archive(request, remember, includeCertificate);
    });
    if (remember) refreshMemory();
  }

  function archiveAll() {
    void perform(portal.archiveAll).catch((error: unknown) => setError(errorText(error)));
  }

  function defaultFor(item: PortalDownloadView) {
    if (!routingRootId || directoryMemory === null) return null;
    const memory = directoryMemory.find(({ kind }) => kind === item.content_kind);
    return {
      destination: { root_id: routingRootId, rel_dir: memory?.rel_dir ?? "未分类" },
      route: memory ? "remembered" as const : "inbox" as const,
    };
  }
  return (
    <aside data-portal-drawer aria-label="下载归档" className="flex min-h-0 w-[min(340px,48%)] shrink-0 flex-col border-l border-line bg-ink-1 text-[12px]">
      <header className="flex h-10 min-w-0 shrink-0 items-center justify-between gap-1 border-b border-line pl-3 pr-1.5">
        <h2 className="truncate text-[13px] font-medium text-zinc-100">下载归档 <span className="ml-0.5 rounded-full bg-white/[0.07] px-1.5 text-[11px] font-normal tabular-nums text-fg-muted">{view.queue.length}</span></h2>
        <button type="button" data-portal-close-drawer aria-label="关闭下载抽屉" title="关闭下载抽屉" onClick={() => setDrawerOpen(false)}
          className="grid size-7 place-items-center rounded-ctl text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94]"><X size={14} aria-hidden="true" /></button>
      </header>
      <div className="grid min-h-0 flex-1 content-start gap-2 overflow-y-auto p-2.5">
        {view.queue.length === 0 && <p className="px-2 py-6 text-center text-fg-faint">暂无待归档的下载。</p>}
        {view.queue.map((item) => (
          <PortalDownloadCard key={`${lib.scopeEpoch}:${item.id}`} item={item} roots={lib.roots} fallback={defaultFor(item)} knownTags={tags}
            includeWebTags={includeWebTags} includeCertificate={includeCertificate} busy={busy} onArchive={archiveItem}
            onDiscard={() => perform(() => portal.discard(item.id))}
            onCreate={() => { void lib.refreshLibrary().catch((error: unknown) => setError(errorText(error))); }} />
        ))}
      </div>
      <footer className="grid gap-1.5 border-t border-line p-2.5">
        {(error ?? memoryError) && <p role="alert" className="break-all text-red-200">{error ?? memoryError}</p>}
        <button type="button" data-portal-archive-all disabled={busy || view.queue.length === 0 || !routingRootId || directoryMemory === null}
          onClick={archiveAll} className="h-8 rounded-ctl bg-sky-500 px-3 font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97] disabled:opacity-40 disabled:hover:bg-sky-500">
          按默认设置全部归档
        </button>
      </footer>
    </aside>
  );
}
