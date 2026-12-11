// 职责：显示原生素材网的等待、休眠、故障与剪辑避让状态。
// 输入：窗口可用状态、Rust 诊断和用户的显式重试回调。
// 输出：中文视口说明、可读的错误码与独立重试按钮。
import { PortalNetworkRestart } from "./PortalNetworkRestart";
import type { PortalDiagnostic } from "../types/generated/PortalDiagnostic";
import type { PortalViewportStatus } from "../types/generated/PortalViewportStatus";

export function PortalStatusOverlay({ status, diagnostic, guardProcess, retry, openNetworkSettings }: {
  status: PortalViewportStatus;
  diagnostic: PortalDiagnostic | null;
  guardProcess: string | null;
  retry: () => void;
  openNetworkSettings: () => void;
}) {
  if (status === "ready") return null;
  if (status === "sleeping") return <p data-portal-sleeping role="status" className="text-fg-muted">素材网已休眠，点击「唤醒」恢复。</p>;
  if (status === "booting") return <p role="status" className="inline-flex items-center gap-2 text-fg-muted">
    <span aria-hidden="true" className="size-1.5 motion-safe:animate-pulse rounded-full bg-sky-400" />正在启动或加载素材网页…</p>;
  const paused = status === "guard_paused";
  return (
    <section className="max-h-full w-[min(32rem,calc(100%-1.5rem))] min-w-0 animate-fade-in overflow-y-auto rounded-dialog bg-ink-2 p-6 text-center shadow-dialog">
      <div role={paused ? "status" : "alert"} className="space-y-2">
        <h2 className="text-[15px] font-medium text-zinc-100">{paused ? "剪辑避让：素材网已暂停" : "素材网页加载失败"}</h2>
        <p data-portal-diagnostic-message className="break-words leading-relaxed text-fg-muted">{diagnostic?.message ?? (paused
          ? "检测到剪辑软件运行；关闭后可手动重试。"
          : "无法启动素材网或打开网页，请重试。")}</p>
        {paused && guardProcess && <p data-portal-guard-process className="break-all text-zinc-300">剪辑进程：{guardProcess}</p>}
        {diagnostic && <p className="break-all text-[11px] text-fg-faint">
          阶段：<code data-portal-diagnostic-stage className="rounded-[4px] bg-white/[0.06] px-1 py-px text-zinc-300">{diagnostic.stage}</code> · 错误码：<code data-portal-diagnostic-code className="rounded-[4px] bg-white/[0.06] px-1 py-px text-zinc-300">{diagnostic.code}</code>
        </p>}
      </div>
      {status === "error" && diagnostic?.stage === "browser_egress"
        ? <PortalNetworkRestart retry={retry} openNetworkSettings={openNetworkSettings} />
        : <div className="mt-5 flex flex-wrap justify-center gap-2">
            <button type="button" data-portal-retry onClick={retry}
              className="h-8 rounded-ctl bg-sky-500 px-3 text-[12px] font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97]">立即重试</button>
            {status === "error" && (
              <button type="button" data-portal-open-network-settings onClick={openNetworkSettings}
                className="h-8 rounded-ctl border border-line-strong bg-white/[0.03] px-3 text-[12px] text-zinc-100 hover:border-line-hover hover:bg-white/[0.06]">打开网络代理设置</button>
            )}
          </div>}
    </section>
  );
}
