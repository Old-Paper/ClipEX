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
  if (status === "sleeping") return <p data-portal-sleeping role="status">素材网已休眠，点击「唤醒」恢复。</p>;
  if (status === "booting") return <p role="status">正在启动或加载素材网页…</p>;
  const paused = status === "guard_paused";
  return (
    <section className="max-h-full w-[min(32rem,calc(100%-1.5rem))] min-w-0 overflow-y-auto rounded-lg border border-white/10 bg-[#202426] p-5 text-center">
      <div role={paused ? "status" : "alert"} className="space-y-2">
        <h2 className="font-medium text-zinc-100">{paused ? "剪辑避让：素材网已暂停" : "素材网页加载失败"}</h2>
        <p data-portal-diagnostic-message className="break-words">{diagnostic?.message ?? (paused
          ? "检测到剪辑软件运行；关闭后可手动重试。"
          : "无法启动素材网或打开网页，请重试。")}</p>
        {paused && guardProcess && <p data-portal-guard-process className="break-all">剪辑进程：{guardProcess}</p>}
        {diagnostic && <p className="break-all text-xs">
          阶段：<code data-portal-diagnostic-stage>{diagnostic.stage}</code> · 错误码：<code data-portal-diagnostic-code>{diagnostic.code}</code>
        </p>}
      </div>
      {status === "error" && diagnostic?.stage === "browser_egress"
        ? <PortalNetworkRestart retry={retry} openNetworkSettings={openNetworkSettings} />
        : <button type="button" data-portal-retry onClick={retry}
          className="mt-4 rounded bg-emerald-800 px-3 py-2 text-zinc-100 hover:bg-emerald-700">立即重试</button>}
    </section>
  );
}
