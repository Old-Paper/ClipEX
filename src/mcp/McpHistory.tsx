// 职责：显示 MCP 最近批次及逐批撤销入口。
// 输入：共享历史、服务事件订阅状态和撤销结果。
// 输出：可重读、可重试的无覆盖整理历史。
import type { McpBatches } from "./useMcpBatches";
import { btnOutlineSm } from "../components/settingsUi";

const actionClass = `${btnOutlineSm} shrink-0`;

export function McpHistory({ batches }: { batches: McpBatches }) {
  const { items, readError, eventError, undoError, undoing, undo, reload } = batches;
  return (
    <div data-mcp-history className="space-y-2">
      {eventError && <p role="alert" className="text-amber-300">未能订阅整理更新，请刷新历史以重连。</p>}
      {readError && <p role="alert" className="break-words text-red-300">{readError}</p>}
      <button type="button" className={actionClass} onClick={reload}>刷新历史</button>
      {!items && !readError && <p role="status" className="text-[12px] text-fg-muted">正在读取历史…</p>}
      {items?.length === 0 && <p className="text-[12px] text-fg-muted">暂无整理记录。</p>}
      {!!items?.length && <ul className="divide-y divide-line overflow-hidden rounded-ctl border border-line bg-ink-0/40">
        {items.map((batch) => (
          <li key={batch.batch_id} data-mcp-batch-id={batch.batch_id}
            className="space-y-1.5 px-3 py-2 transition-colors duration-150 hover:bg-white/[0.03]">
            <div className="flex items-center justify-between gap-3">
              <div className="min-w-0 break-words">
                <p className="text-[12px] text-zinc-100">{batch.summary}</p>
                <p className="text-[11px] text-fg-muted">影响数量：{batch.affected_count}</p>
              </div>
              {batch.undone ? <span className="shrink-0 rounded-full bg-white/[0.05] px-2 py-0.5 text-[11px] text-fg-faint">已撤销</span> : (
                <button type="button" data-mcp-undo disabled={undoing !== null} className={actionClass}
                  onClick={() => void undo(batch.batch_id)}>
                  {undoing === batch.batch_id ? "正在撤销…" : undoError?.batchId === batch.batch_id ? "重试撤销" : "撤销"}
                </button>
              )}
            </div>
            {undoError && undoError.batchId === batch.batch_id && <p data-mcp-undo-error role="alert" className="break-words text-[11px] text-red-300">{undoError.text}</p>}
          </li>
        ))}
      </ul>}
      {undoError && !items?.some((item) => item.batch_id === undoError.batchId) && (
        <p data-mcp-undo-error role="alert" className="break-words text-red-300">{undoError.text}</p>
      )}
    </div>
  );
}
