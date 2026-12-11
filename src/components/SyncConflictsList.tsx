// 职责：展示合并过程中保留的冲突归档摘要。
// 输入：冲突摘要读取函数和最新已知冲突计数。
// 输出：时间倒序、可刷新且区分读取失败与空状态的归档列表。
import { useEffect, useState } from "react";
import { syncErrorText, syncTime } from "../lib/syncText";
import type { SyncConflictInfo } from "../types/generated/SyncConflictInfo";
import { btnGhost, card, cardTitle, hint } from "./settingsUi";

const entityLabels = new Map([["asset", "素材"], ["note", "备注"], ["labels", "标签组"]]);

export function SyncConflictsList({ load, count }: {
  load: () => Promise<SyncConflictInfo[]>;
  count: number | undefined;
}) {
  const [items, setItems] = useState<SyncConflictInfo[] | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    let live = true;
    setLoading(true);
    setError("");
    void load().then((records) => {
      if (live) setItems([...records].sort((a, b) => b.timestamp - a.timestamp || a.filename.localeCompare(b.filename)));
    }, (reason: unknown) => {
      if (live) setError(syncErrorText(reason));
    }).finally(() => {
      if (live) setLoading(false);
    });
    return () => { live = false; };
  }, [load, revision, count]);

  return (
    <section aria-label="冲突归档" className={card}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className={cardTitle}>冲突归档{items?.length ? `（${items.length}）` : ""}</h3>
        <button type="button" onClick={() => setRevision((n) => n + 1)} disabled={loading} className={btnGhost}>
          刷新
        </button>
      </div>
      <p className={hint}>合并时落选的旧版备注、标签或其他元数据保留在本地。此历史归档只读，不能在此处恢复或改写。</p>
      {loading && <p role="status" className="text-fg-faint">正在读取冲突归档…</p>}
      {error && <p role="alert" className="text-red-300">读取冲突归档失败：{error}{items && " 下方为上次读取的结果。"}</p>}
      {!loading && !error && items?.length === 0 && <p className="text-fg-muted">暂无冲突归档。</p>}
      {!!items?.length && (
        <ul className="max-h-52 divide-y divide-line overflow-y-auto rounded-ctl border border-line bg-ink-0/50">
          {items.map((item) => (
            <li key={item.filename} className="space-y-1 px-3 py-2 hover:bg-white/[0.02]">
              <div className="flex flex-wrap gap-x-3 text-[11px] text-fg-muted">
                <time className="tabular-nums">{syncTime(item.timestamp)}</time>
                <span className="rounded-full bg-white/[0.06] px-1.5 text-zinc-300">{entityLabels.get(item.entity_type) ?? item.entity_type}</span>
              </div>
              <p className="break-all text-[11px] text-fg-faint">关联 ID：{item.asset_id}</p>
              <p className="break-all font-mono text-[11px] text-zinc-300">{item.filename}</p>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
