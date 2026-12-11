// 职责：在顶栏以状态胶囊显示扫描进度、扫描结果与数据库健康摘要。
// 输入：素材库的扫描中根、各根扫描反馈与数据库健康状态。
// 输出：带 role="status" 的胶囊、悬停明细与读屏用健康文本；不触发扫描。
import { Loader2 } from "lucide-react";
import type { Library, ScanFeedback } from "../hooks/useLibrary";
import { baseName } from "../lib/media";

export function ScanStatus({ lib }: { lib: Library }) {
  const rootId = lib.scanning ?? lib.rootId ?? lib.lastScanRootId;
  const root = lib.roots.find((r) => r.root_id === rootId);
  const running = lib.scanning !== null;
  const visibleRoots = lib.rootId === null && !running ? lib.roots : root ? [root] : [];
  const completed = visibleRoots.flatMap((item) => {
    const feedback = lib.feedback[item.root_id];
    return feedback ? [{ name: baseName(item.display_path), feedback }] : [];
  });
  const failed = !running && (!!lib.healthError || completed.some(({ feedback }) => !!feedback.error));
  const partial = completed.some(({ feedback }) => feedback.summary?.complete === false);
  const ready = completed.length > 0 || !!lib.health;
  const label = running ? "扫描中" : lib.healthError ? "库异常" : failed ? "扫描失败" : partial
    ? "扫描未完整" : completed.length ? "扫描完成" : ready ? "就绪" : "检查中";
  const summaries = completed.map(({ name, feedback }) => formatScan(name, feedback));
  const health = lib.healthError ? `数据库异常：${lib.healthError}` : lib.health
    ? `库正常 · SQLite ${lib.health.sqlite_version} · v${lib.health.user_version} · ${lib.health.journal_mode.toUpperCase()}`
    : "检查数据库…";
  const title = [
    running && root ? `正在扫描：${baseName(root.display_path)}` : label,
    ...summaries,
    health,
  ].join("\n");
  const dot = failed ? "bg-red-400 shadow-[0_0_0_3px_rgb(248_113_113/.18)]"
    : partial ? "bg-amber-400 shadow-[0_0_0_3px_rgb(251_191_36/.18)]"
      : ready ? "bg-emerald-400 shadow-[0_0_0_3px_rgb(52_211_153/.16)]" : "bg-zinc-500";

  return (
    <span
      role="status"
      title={title}
      data-testid="scan-summary"
      className={`inline-flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border px-2.5 text-[11px] transition-colors duration-300 ${
        running ? "border-sky-400/30 bg-accent-soft text-sky-100" : "border-line text-fg-muted hover:border-line-strong"
      }`}
    >
      {running ? <Loader2 size={11} className="animate-spin text-sky-300" /> : (
        <span className={`size-1.5 rounded-full transition-colors duration-300 ${dot}`} />
      )}
      {label}
      <span className="sr-only" data-testid="health">{health}</span>
    </span>
  );
}

function formatScan(name: string, feedback: ScanFeedback) {
  const elapsed = `耗时 ${(feedback.elapsedMs / 1000).toFixed(2)} 秒`;
  const s = feedback.summary;
  if (!s) return `${name}：扫描失败 · ${feedback.error ?? "未知原因"} · ${elapsed}`;
  const parts = [`已见 ${s.files_seen}`, `入库 ${s.indexed}`, `未变 ${s.unchanged}`, `重绑 ${s.rebound}`, elapsed];
  if (s.marked_missing) parts.push(`缺失 ${s.marked_missing}`);
  if (s.removed_ignored) parts.push(`清理已忽略的索引 ${s.removed_ignored} 条`);
  if (s.thumbs_pending) parts.push(`封面待生成 ${s.thumbs_pending}`);
  if (s.thumbs_failed) parts.push(`封面失败 ${s.thumbs_failed}`);
  if (!s.complete) parts.push("未完整");
  if (!s.ffmpeg_available) parts.push("未检测到 FFmpeg");
  return `${name}：${feedback.forced ? "强制重扫" : "增量扫描"} · ${parts.join(" · ")}`;
}
