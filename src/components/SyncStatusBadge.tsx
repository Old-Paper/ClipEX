// 职责：在顶栏以小云朵显示同步、资源守护与冲突提醒。
// 输入：最新同步状态、读取错误文本及直达设置页的回调。
// 输出：可键盘操作的同步入口和脱敏的悬停摘要。
import { Cloud, LoaderCircle } from "lucide-react";
import { maskedAccount, syncErrorText, syncModeText, syncPhaseText, syncStateText, syncTime } from "../lib/syncText";
import type { SyncProgress } from "../types/generated/SyncProgress";
import type { SyncStatus } from "../types/generated/SyncStatus";
import { SyncProgressBar, syncProgressText } from "./SyncProgressBar";

export function SyncStatusBadge({ status, progress, error, onOpen }: {
  status: SyncStatus | null;
  progress: SyncProgress | null;
  error: string;
  onOpen: () => void;
}) {
  const phase = status?.current_phase ? syncPhaseText[status.current_phase] : null;
  const active = progress !== null || status?.state === "syncing" || status?.state === "authorizing";
  const failed = !!error || status?.state === "error" || !!status?.last_error && status.state !== "paused_by_guard";
  const paused = status?.state === "paused_by_guard";
  const count = status?.conflict_count ?? 0;
  const enabled = !!status?.connected && status.mode !== "disabled";
  const label = status && status.state !== "idle" ? syncStateText[status.state] : enabled ? "云同步空闲" : "未连接云同步";
  const tone = failed ? "text-red-300" : paused || count ? "text-amber-300" : active ? "text-sky-300" : enabled ? "text-teal-400" : "text-zinc-500";
  const title = progress ? syncProgressText(progress) : [
    label,
    phase,
    status?.connected && maskedAccount(status.account_email),
    status && `模式：${syncModeText[status.mode]}`,
    status?.connected && `上次同步：${syncTime(status.last_sync_at)}`,
    count > 0 && `冲突归档：${count}`,
    error || (status?.last_error ? syncErrorText(status.last_error) : paused ? syncErrorText({ code: "guard_paused" }) : ""),
  ].filter(Boolean).join("\n");

  return (
    <button type="button" title={title} aria-label="打开谷歌云盘同步设置" aria-haspopup="dialog"
      data-testid="sync-status" onClick={onOpen}
      className={`relative inline-flex h-7 shrink-0 items-center justify-center gap-1 rounded px-1.5 hover:bg-white/[0.07] ${tone}`}>
      {active ? <LoaderCircle size={13} className="motion-safe:animate-spin" aria-hidden="true" /> : <Cloud size={14} aria-hidden="true" />}
      {active && <span className="hidden whitespace-nowrap text-[10px] min-[1100px]:inline">{phase ?? label}</span>}
      {count > 0 ? <span className="text-[9px] tabular-nums">{Math.min(count, 99)}{count > 99 ? "+" : ""}</span>
        : (paused || failed) && <span className="absolute right-0.5 top-1 h-1.5 w-1.5 rounded-full bg-current" aria-hidden="true" />}
      <SyncProgressBar value={progress} placement="toolbar" />
    </button>
  );
}
