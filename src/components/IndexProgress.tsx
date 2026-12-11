// 职责：显示前台路径登记与后台媒体补齐，完成后淡出。
// 输入：前台锁说明、Rust 主窗口事件和重建时的状态快照。
// 输出：不拦截搜索、浏览或拖放的底部进度与锁提示。
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useEffect, useState } from "react";
import { mediaEnrichmentStatus } from "../api/mediaEnrichment";
import type { MediaEnrichmentStatus } from "../types/generated/MediaEnrichmentStatus";

export function IndexProgress({ foreground }: { foreground: string | null }) {
  const [status, setStatus] = useState<MediaEnrichmentStatus | null>(null);
  const [show, setShow] = useState(false);
  useEffect(() => {
    let disposed = false;
    let eventReceived = false;
    let stop: (() => void) | undefined;
    const accept = (next: MediaEnrichmentStatus, event: boolean) => {
      if (disposed) return;
      setStatus(next);
      if (event || next.running || next.queued || next.paused) setShow(true);
    };
    void getCurrentWebviewWindow().listen<MediaEnrichmentStatus>("media-enrichment-status", ({ payload }) => {
      eventReceived = true;
      accept(payload, true);
    }).then((unlisten) => {
      if (disposed) unlisten();
      else stop = unlisten;
    }).catch(() => { /* A missing event listener must not disable browsing. */ }).then(async () => {
      if (disposed) return;
      const snapshot = await mediaEnrichmentStatus();
      if (!eventReceived) accept(snapshot, false);
    }).catch(() => { /* The frontend can render without optional progress. */ });
    return () => { disposed = true; stop?.(); };
  }, []);

  const active = !!(status?.running || status?.queued || status?.paused);
  useEffect(() => {
    if (!show || active || !status) return;
    const hide = setTimeout(() => setShow(false), 3200);
    return () => clearTimeout(hide);
  }, [active, status, show]);

  if (!foreground && !status) return null;
  const background = status && [
    status.paused ? "媒体补齐已暂停" : active ? "后台补齐缩略图、时长和颜色" : "本轮后台补齐已结束",
    `待处理 ${status.queued}`, `已补齐 ${status.completed}`,
    status.failed > 0 && `失败 ${status.failed}`, status.skipped > 0 && `跳过 ${status.skipped}`,
    status.locked > 0 && `文件被占用 ${status.locked}（已登记，解锁后可重扫）`,
    status.timed_out > 0 && `超时 ${status.timed_out}`,
    (status.inaccessible ?? 0) > 0 && `暂不可读 ${status.inaccessible}`,
  ].filter(Boolean).join(" · ");
  const visible = !!foreground || show;
  return <div role="status" aria-hidden={!foreground && !show} data-index-progress
    className={`pointer-events-none fixed bottom-12 right-3 z-[85] flex max-w-[min(36rem,90vw)] items-start gap-2.5 rounded-[10px] bg-ink-3/95 px-3 py-2 text-[12px] text-zinc-200 shadow-float backdrop-blur-md transition-[opacity,translate] duration-300 ease-out-quint motion-reduce:transition-none ${visible ? "translate-y-0 opacity-100" : "translate-y-2 opacity-0"}`}>
    <span aria-hidden="true" className={`mt-[5px] size-1.5 shrink-0 rounded-full ${active || foreground ? "bg-sky-400 motion-safe:animate-pulse" : "bg-emerald-400"}`} />
    <div className="min-w-0 space-y-0.5">
      {foreground && <div data-foreground-index>{foreground} · 浏览、搜索和拖出仍可用</div>}
      {show && <div data-background-enrichment className="text-fg-muted">{background}</div>}
    </div>
  </div>;
}
