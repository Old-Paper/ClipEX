// 职责：展示 AI 队列状态并确认仅启动当前活动库的批次。
// 输入：活动库、作用域与共享队列快照。
// 输出：状态、进度、暂停／继续／取消和显式批量发送确认。
import { Sparkles } from "lucide-react";
import { useState } from "react";
import type { ScopeReader } from "../lib/workspaceTabs";
import type { AiQueueAction } from "../types/generated/AiQueueAction";
import type { RootInfo } from "../types/generated/RootInfo";
import { controlAiQueue, startAiBatch } from "./ipc";
import { runAiQueueCommand, useAiRuntime } from "./runtime";
import { aiErrorText, summarizeAiQueue } from "./uiRules.mjs";

const button = "h-7 rounded-ctl border border-line-strong bg-white/[0.03] px-2.5 text-zinc-100 hover:border-line-hover hover:bg-white/[0.06] active:scale-[.97] disabled:opacity-40";

export function AiQueueBadge({ root, roots, scopeEpoch, readScope }: {
  root: RootInfo | null;
  roots: RootInfo[];
  scopeEpoch: number;
  readScope: ScopeReader;
}) {
  const { config, queue, working } = useAiRuntime();
  const [open, setOpen] = useState(false);
  const [confirm, setConfirm] = useState<{ id: string; epoch: number } | null>(null);
  const [failure, setFailure] = useState("");
  if (!config?.enabled && (!queue || queue.phase === "idle")) return null;
  const { phase, label, progress, resumable } = summarizeAiQueue(queue);
  const idle = phase === "idle";
  const queueRoot = roots.find((entry) => entry.root_id === queue?.root_id);
  const confirming = !!confirm && confirm.id === root?.root_id && confirm.epoch === scopeEpoch;

  async function run(action: AiQueueAction | "start") {
    if (working) return;
    const activeScope = readScope();
    if (action === "start" && (!confirm || !root || activeScope.activeRootId !== confirm.id || activeScope.scopeEpoch !== confirm.epoch)) return;
    setFailure("");
    try {
      await runAiQueueCommand(action === "start" && root ? () => startAiBatch(root.root_id) : () => controlAiQueue(action as AiQueueAction));
      setConfirm(null);
    } catch (error) {
      setFailure(aiErrorText(error));
    }
  }

  return (
    <div className="relative shrink-0" onKeyDown={(event) => {
      if (event.key === " ") event.stopPropagation();
      if (open && event.key === "Escape") { event.stopPropagation(); setOpen(false); setConfirm(null); }
    }}>
      <button type="button" data-testid="ai-queue" aria-label={`AI 队列：${label}`} aria-controls="ai-queue-controls" aria-expanded={open}
        title={`AI 队列：${label}`} onClick={() => { setOpen(!open); setConfirm(null); }}
        className="inline-flex h-7 items-center gap-1.5 rounded-full border border-sky-400/25 bg-accent-soft px-2 text-[11px] text-sky-100 hover:border-sky-400/45 aria-expanded:border-sky-400/60 active:scale-[.97]">
        <Sparkles size={12} aria-hidden />
        <span data-testid="ai-queue-state" data-phase={phase} className="whitespace-nowrap">
          <span className="hidden min-[1100px]:inline">AI · </span>{label}{!idle && progress && ` ${progress}`}
        </span>
      </button>
      {open && <section id="ai-queue-controls" aria-label="AI 队列操作" className="absolute right-0 top-full z-[80] mt-2 w-72 origin-top-right animate-pop-in space-y-2.5 rounded-card bg-ink-3 p-3.5 text-[12px] leading-relaxed text-fg-muted shadow-float">
        <p className="text-[13px] font-semibold text-zinc-100">AI 队列 · {label}</p>
        {queueRoot && <p className="truncate" title={queueRoot.display_path}>任务库：{queueRoot.display_path}</p>}
        {!!queue?.total && <p>完成 {queue.completed} / {queue.total} · 待处理 {queue.pending}</p>}
        {phase === "editor_pause" && <p>剪辑避让解除后，批处理自动继续。</p>}
        {phase === "rate_limited" && <p>请等待服务限流解除后点击继续。</p>}
        {!!queue?.last_error_code && <p className="text-amber-200">{aiErrorText(queue.last_error_code)}</p>}
        {failure && <p role="alert" className="text-red-300">{failure}</p>}
        {idle ? <div className="space-y-2">
          <p className="truncate" title={root?.display_path}>{root ? `当前库：${root.display_path}` : "请先选择已挂载的素材库。"}</p>
          {!confirming ? <button type="button" data-testid="ai-queue-start" disabled={!config?.enabled || !root || working} className={button}
            onClick={() => { if (root) setConfirm({ id: root.root_id, epoch: scopeEpoch }); }}>批量识别当前库</button>
            : <>
              <p>此批次仅处理上方素材库，并向所选端点发送缩略图或允许的音频片段。</p>
              <div className="flex gap-2">
                <button type="button" data-testid="ai-queue-start-confirm" disabled={working} className={button}
                  onClick={() => void run("start")}>同意并开始</button>
                <button type="button" className={button} onClick={() => setConfirm(null)}>返回</button>
              </div>
            </>}
        </div> : queue?.root_id ? <div className="flex flex-wrap gap-2">
          {resumable ? <button type="button" data-testid="ai-queue-resume" disabled={working} className={button}
            onClick={() => void run("resume")}>继续</button>
            : <button type="button" data-testid="ai-queue-pause" disabled={working} className={button}
              onClick={() => void run("pause")}>暂停</button>}
          <button type="button" data-testid="ai-queue-cancel" disabled={working} className={button} onClick={() => void run("cancel")}>取消队列</button>
        </div> : <p>正在处理单项素材；批处理可在待命时启动。</p>}
      </section>}
    </div>
  );
}
