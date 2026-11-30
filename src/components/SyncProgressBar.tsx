// 职责：在同步入口与设置卡片显示同一份脱敏进度。
// 输入：数字进度、阶段和显示位置，不接收账号或路径。
// 输出：顶栏 2px 或设置页 3px 的进度条与简洁中文摘要。
import type { SyncProgress } from "../types/generated/SyncProgress";
import type { SyncProgressPhase } from "../types/generated/SyncProgressPhase";
import "./syncProgress.css";

const phases: Record<SyncProgressPhase, string> = {
  preflight: "正在检查同步环境",
  download_snapshot: "正在读取云端元数据",
  export_snapshot: "正在准备本地元数据",
  upload_snapshot: "正在上传元数据",
  sync_media: "正在同步素材",
  restore_media: "正在恢复素材",
  bisync: "正在双向同步素材",
  done: "同步完成",
};

function formatBytes(bytes: number) {
  if (bytes < 1_000) return `${bytes} B`;
  const units = ["kB", "MB", "GB", "TB", "PB", "EB"];
  const index = Math.min(units.length, Math.floor(Math.log10(bytes) / 3));
  return `${(bytes / 1_000 ** index).toFixed(1)} ${units[index - 1]}`;
}

export function syncProgressText(value: SyncProgress) {
  const phase = phases[value.phase];
  const root = value.root_total > 1 ? ` · 库 ${value.root_index}/${value.root_total}` : "";
  const percent = value.percent === null ? "" : ` · ${value.percent}%`;
  const sizes = value.total_bytes > 0 ? `${formatBytes(value.done_bytes)} / ${formatBytes(value.total_bytes)}`
    : value.total_files > 0 ? `${value.done_files} / ${value.total_files} 个文件` : "";
  return `${phase}${root}${percent}${sizes ? ` (${sizes})` : ""}`;
}

export function SyncProgressBar({ value, placement }: {
  value: SyncProgress | null;
  placement: "toolbar" | "settings";
}) {
  if (!value || value.phase === "done") return null;
  const toolbar = placement === "toolbar";
  const summary = syncProgressText(value);
  const percent = value.percent;
  return (
    <div className={toolbar ? "pointer-events-none absolute inset-x-0 bottom-0" : "space-y-1.5"}>
      <div data-testid={`sync-progress-${placement}`} role="progressbar"
        aria-label={summary} aria-valuenow={percent ?? undefined}
        className={`relative overflow-hidden rounded-full bg-white/10 ${toolbar ? "h-[2px]" : "h-[3px]"}`}>
        <div className={`h-full rounded-full bg-sky-400/80 ${percent === null ? "sync-progress-flow w-1/3" : "motion-safe:transition-[width] motion-safe:duration-300"}`}
          style={percent === null ? undefined : { width: `${percent}%` }} />
      </div>
      {!toolbar && <p className="text-[11px] tabular-nums text-zinc-400">{summary}</p>}
    </div>
  );
}
