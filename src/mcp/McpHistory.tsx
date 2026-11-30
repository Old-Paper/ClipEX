// 职责：显示 MCP 最近批次及逐批撤销入口。
// 输入：共享历史、服务事件订阅状态和撤销结果。
// 输出：可重读、可重试的无覆盖整理历史。
import type { McpBatches } from "./useMcpBatches";

const actionClass = "shrink-0 rounded border border-white/10 px-2.5 py-1 text-zinc-100 hover:bg-white/10 disabled:opacity-40";

export function McpHistory({ batches }: { batches: McpBatches }) {
  const { items, readError, eventError, undoError, undoing, undo, reload } = batches;
  return (
    <div data-mcp-history className="space-y-2">
      {eventError && <p role="alert" className="text-amber-300">未能订阅整理更新，请刷新历史以重连。</p>}
      {readError && <p role="alert" className="break-words text-red-300">{readError}</p>}
      <button type="button" className={actionClass} onClick={reload}>刷新历史</button>
      {!items && !readError && <p role="status" className="text-zinc-400">正在读取历史…</p>}
      {items?.length === 0 && <p className="text-zinc-400">暂无整理记录。</p>}
      {!!items?.length && <ul className="divide-y divide-white/10">
        {items.map((batch) => (
          <li key={batch.batch_id} data-mcp-batch-id={batch.batch_id} className="space-y-1.5 py-2">
            <div className="flex items-center justify-between gap-2">
              <div className="min-w-0 break-words">
                <p className="text-zinc-100">{batch.summary}</p>
                <p className="text-zinc-400">影响数量：{batch.affected_count}</p>
              </div>
              {batch.undone ? <span className="shrink-0 text-zinc-400">已撤销</span> : (
                <button type="button" data-mcp-undo disabled={undoing !== null} className={actionClass}
                  onClick={() => void undo(batch.batch_id)}>
                  {undoing === batch.batch_id ? "正在撤销…" : undoError?.batchId === batch.batch_id ? "重试撤销" : "撤销"}
                </button>
              )}
            </div>
            {undoError && undoError.batchId === batch.batch_id && <p data-mcp-undo-error role="alert" className="break-words text-red-300">{undoError.text}</p>}
          </li>
        ))}
      </ul>}
      {undoError && !items?.some((item) => item.batch_id === undoError.batchId) && (
        <p data-mcp-undo-error role="alert" className="break-words text-red-300">{undoError.text}</p>
      )}
    </div>
  );
}
