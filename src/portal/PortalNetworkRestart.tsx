// 职责：在浏览器出口错误卡上提供显式的保存并重启入口。
// 输入：主窗设置与进程操作 IPC；不采纳网页输入作为配置。
// 输出：原位进度与错误提示；保留当前代理模式，成功写盘才请求重启。
import { useRef, useState } from "react";
import { RestartAfterSaveError } from "../components/networkProxyAction";
import { runProxyAction } from "../components/settingsActions";

export function PortalNetworkRestart({ openNetworkSettings, retry }: { openNetworkSettings: () => void; retry: () => void }) {
  const [state, setState] = useState<"idle" | "saving" | "restarting" | "save_error" | "restart_error">("idle");
  const busy = state === "saving" || state === "restarting";
  const pending = useRef(false);

  async function restart() {
    if (pending.current) return;
    pending.current = true;
    setState("saving");
    try {
      await runProxyAction("restart", null, () => setState("restarting"));
    } catch (error) {
      pending.current = false;
      setState(error instanceof RestartAfterSaveError ? "restart_error" : "save_error");
    }
  }

  return (
    <>
      <p className="mt-3 text-[12px] leading-relaxed text-fg-muted">重启会按已保存的模式重新读取代理；如需切换模式，请打开网络代理设置。</p>
      <div className="mt-5 flex flex-wrap justify-center gap-2">
        <button type="button" data-portal-network-restart aria-disabled={busy} onClick={() => void restart()}
          className="h-8 rounded-ctl bg-sky-500 px-3 text-[12px] font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97] aria-disabled:opacity-50">保存并立即重启</button>
        <button type="button" data-portal-network-settings disabled={busy} onClick={openNetworkSettings}
          className="h-8 rounded-ctl border border-line-strong bg-white/[0.03] px-3 text-[12px] text-zinc-100 hover:border-line-hover hover:bg-white/[0.06] disabled:opacity-50">打开网络代理设置</button>
        <button type="button" data-portal-retry disabled={busy} onClick={retry}
          className="h-8 rounded-ctl px-3 text-[12px] text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100 disabled:opacity-50">立即重试</button>
      </div>
      {busy && <p role="status" className="mt-3 text-[12px] text-sky-200">{state === "saving" ? "正在保存设置…" : "设置已保存，正在重启 ClipEX…"}</p>}
      {state === "save_error" && <p role="alert" className="mt-3 text-[12px] text-red-300">无法保存设置，未重启 ClipEX。请重试。</p>}
      {state === "restart_error" && <p role="alert" className="mt-3 text-[12px] text-red-300">设置已保存，但未能重启 ClipEX。请重试，或彻底退出后重新打开。</p>}
    </>
  );
}
