// 职责：展示交换对健康，并要求用户显式确认危险的初始化或恢复。
// 输入：当前后端健康视图、操作锁与确认回调。
// 输出：仅在当前检查允许时提交对应操作与不透明确认凭据。
import { useState } from "react";
import { bisyncReasonText, bisyncStateText } from "../lib/syncText";
import type { BisyncHealth } from "../types/generated/BisyncHealth";
import type { BisyncPreparation } from "../types/generated/BisyncPreparation";
import { btnOutlineSm as button, card, cardTitle, hint, warnBox } from "./settingsUi";

export function BisyncHealthCard({ health, loading, error, locked, enabled, refresh, prepare }: {
  health: BisyncHealth | null;
  loading: boolean;
  error: string;
  locked: boolean;
  enabled: boolean;
  refresh: () => void;
  prepare: (action: BisyncPreparation, confirmation: string) => void;
}) {
  const [review, setReview] = useState<BisyncHealth | null>(null);
  const action = health?.state === "needs_init" ? "initialize" : health?.state === "needs_recovery" ? "recover" : null;
  const confirmation = health?.confirmation;
  const label = action === "initialize" ? "初始化双向同步" : "恢复双向同步";
  const ready = health?.state === "ready";

  return (
    <section aria-label="双向同步健康" data-testid="bisync-health" data-state={health?.state} className={card}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className={cardTitle}>双向同步健康</h3>
        <button type="button" className={button} data-testid="bisync-health-refresh" disabled={locked || loading || !enabled}
          onClick={() => { setReview(null); refresh(); }}>重新检查</button>
      </div>
      {loading && <p role="status" className="text-fg-faint">正在检查双向同步清单…</p>}
      {error && <p role="alert" className="break-words text-amber-200">无法检查双向同步：{error}</p>}
      {!enabled && <p className={hint}>请先连接 Google 账号，并保存专用交换目录及配对 ID。</p>}
      {health && (
        <>
          <p className={`flex items-center gap-1.5 ${ready ? "text-emerald-300" : "text-amber-200"}`}>
            <span aria-hidden="true" className={`size-1.5 shrink-0 rounded-full ${ready ? "bg-emerald-400" : "bg-amber-400"}`} />
            {bisyncStateText[health.state]}
          </p>
          <p className={`break-words ${hint}`}>{bisyncReasonText[health.reason]}</p>
          {action && confirmation && (review === health ? (
            <div role="group" aria-label={`${label}确认`} className={`${warnBox} animate-rise-in space-y-2`}>
              <p className="break-words">
                将先试运行 Rclone <code className="font-mono">--resync</code>，通过后实际复制两端缺少的文件并重建双向清单，不只是试运行。
                遇到同路径但内容不同的文件会停止，不会覆盖。请先核对交换对，并备份两端的重要文件。
              </p>
              <div className="flex flex-wrap gap-2">
                <button type="button" data-testid="bisync-prepare-confirm" className={button} disabled={locked}
                  onClick={() => { setReview(null); prepare(action, confirmation); }}>确认{label}</button>
                <button type="button" className={button} onClick={() => setReview(null)}>返回</button>
              </div>
            </div>
          ) : <button type="button" className={button} disabled={locked}
            data-testid={action === "initialize" ? "bisync-initialize" : "bisync-recover"}
            onClick={() => setReview(health)}>{label}</button>)}
        </>
      )}
    </section>
  );
}
