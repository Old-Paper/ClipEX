// 职责：在主窗口提示最新可撤销的 MCP 整理。
// 输入：共享历史、当前撤销状态及打开设置的回调。
// 输出：一键撤销、可重试的冲突提示和历史入口。
import { useEffect, useRef } from "react";
import { noticeClock } from "../lib/mcpNotice";
import { hasBlockingPanel } from "../lib/folderSidebar";
import { getPreview } from "../preview/store";
import type { McpBatches } from "./useMcpBatches";

const actionClass = "h-7 shrink-0 rounded-ctl border border-line-strong bg-white/[0.03] px-2.5 text-zinc-100 hover:border-line-hover hover:bg-white/[0.06] active:scale-[.97] disabled:opacity-40";

export function McpUndoBar({ batches, onOpenHistory }: { batches: McpBatches; onOpenHistory: () => void }) {
  const { notice } = batches;
  if (!notice) return null;
  return <Notice key={notice.batch_id} batches={batches} latest={notice} onOpenHistory={onOpenHistory} />;
}

function Notice({ batches, latest, onOpenHistory }: { batches: McpBatches; latest: NonNullable<McpBatches["notice"]>; onOpenHistory: () => void }) {
  const { undoError, undoing, undo, dismiss } = batches;
  const bar = useRef<HTMLElement>(null);
  useEffect(() => {
    const node = bar.current;
    if (!node) return;
    const clock = noticeClock();
    let timer: number;
    const resume = () => {
      clearTimeout(timer);
      timer = window.setTimeout(() => dismiss(latest.batch_id), clock.resume(performance.now()));
    };
    const pause = () => { clearTimeout(timer); clock.pause(performance.now()); };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing || hasBlockingPanel()
        || document.querySelector('[role="menu"], [data-browse-popup], [data-testid="color-filter-popup"]')
        || getPreview().mode === "quicklook") return;
      event.preventDefault();
      event.stopPropagation();
      dismiss(latest.batch_id);
    };
    if (!node.matches(":hover")) resume();
    node.addEventListener("mouseenter", pause);
    node.addEventListener("mouseleave", resume);
    window.addEventListener("keydown", escape, true);
    return () => {
      clearTimeout(timer);
      node.removeEventListener("mouseenter", pause);
      node.removeEventListener("mouseleave", resume);
      window.removeEventListener("keydown", escape, true);
    };
  }, [latest.batch_id, dismiss]);
  return (
    <aside ref={bar} data-mcp-undo-bar aria-label="MCP 整理撤销" className="relative shrink-0 animate-rise-in space-y-1.5 border-t border-line bg-ink-1 py-2 pl-5 pr-3 text-[12px] text-zinc-200 before:absolute before:inset-y-2 before:left-2 before:w-[3px] before:rounded-full before:bg-sky-400">
      <div className="flex flex-wrap items-center gap-2">
        {latest && <>
          <p role="status" className="min-w-0 flex-1 break-words">
            最近 MCP 整理：{latest.summary}（影响数量：{latest.affected_count}）
          </p>
          <button type="button" data-mcp-undo disabled={undoing !== null}
            className="h-7 shrink-0 rounded-ctl bg-sky-500 px-3 font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97] disabled:opacity-40"
            onClick={() => void undo(latest.batch_id)}>
            {undoing === latest.batch_id ? "正在撤销…" : undoError?.batchId === latest.batch_id ? "重试撤销" : "撤销"}
          </button>
        </>}
        <button type="button" className={actionClass} onClick={() => { dismiss(latest.batch_id); onOpenHistory(); }}>查看整理历史</button>
        <button type="button" aria-label="关闭最近 MCP 整理提示" className={actionClass} onClick={() => dismiss(latest.batch_id)}>×</button>
      </div>
      {undoError?.batchId === latest.batch_id && <p data-mcp-undo-error role="alert" className="break-words text-red-300">{undoError.text}</p>}
    </aside>
  );
}
