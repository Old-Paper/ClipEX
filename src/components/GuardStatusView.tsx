// 职责：为顶栏和设置面板格式化同一份最新资源守护状态。
// 输入：ts-rs 生成的 GuardStatus；null 代表暂未取得状态。
// 输出：当前内存徽标、可悬停查看的详情以及设置页的实时明细。
import { Activity } from "lucide-react";
import type { GuardStatus } from "../types/generated/GuardStatus";

function memoryText(status: GuardStatus) {
  const { tree_rss_mb: used, effective_limit_mb: limit } = status;
  const usage = used === 0 ? "未知" : `${used} MB`;
  return limit === null ? `${usage} / 不限制` : `${usage} / ${limit} MB`;
}

function editorText(status: GuardStatus) {
  if (!status.editor_active) return "未避让";
  return status.active_editor_name ? `避让中：${status.active_editor_name}` : "避让中";
}

function details(status: GuardStatus, usage = memoryText(status)): [string, string][] {
  return [
    ["进程树内存", usage],
    ["剪辑避让", editorText(status)],
    ["内存降载", status.memory_shedding ? "进行中" : "未触发"],
    ["整机 CPU", `${status.cpu_percent.toFixed(1)}%`],
    ["键鼠空闲", `${status.idle_secs} 秒`],
    ["闲时条件", status.idle_ready ? "已满足" : "未满足"],
    ["后台任务", status.background_paused ? "已暂停" : "未暂停"],
  ];
}

export function GuardBadge({ status }: { status: GuardStatus | null }) {
  const warning = status?.editor_active || status?.memory_shedding;
  const label = status?.tree_rss_mb ? `${status.tree_rss_mb} MB` : "—";
  const title = status ? details(status, label).map(([key, value]) => `${key}：${value}`).join("\n") : "暂未取得资源守护状态";
  return (
    <span
      title={title}
      data-testid="guard-status"
      className={`inline-flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border px-2 text-[11px] tabular-nums transition-colors duration-300 ${
        warning ? "border-amber-400/30 bg-amber-400/10 text-amber-200" : "border-line text-fg-muted hover:border-line-strong"
      }`}
    >
      <Activity size={12} aria-hidden="true" className={warning ? "text-amber-300" : "text-fg-faint"} />
      <span className="hidden min-[1100px]:inline">{label}</span>
    </span>
  );
}

export function GuardStatusDetails({ status }: { status: GuardStatus | null }) {
  if (!status) return <p className="text-zinc-500">暂未取得资源守护状态，正在重试…</p>;
  return (
    <dl className="grid gap-x-6 gap-y-2 sm:grid-cols-2" data-testid="guard-details">
      {details(status).map(([name, value]) => (
        <div key={name} className="flex min-w-0 flex-wrap items-baseline justify-between gap-x-2">
          <dt className="shrink-0 text-zinc-500">{name}</dt>
          <dd className="min-w-0 break-all text-zinc-200 tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}
