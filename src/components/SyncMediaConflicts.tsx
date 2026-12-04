// 职责：展示待处理媒体冲突并引导用户显式选择版本与挂载根。
// 输入：同步发现记录、当前挂载根、后台锁与类型化处置回调。
// 输出：先选择并核对目标，再提交一个处置请求；不直接操作文件。
import { useState } from "react";
import type { RootInfo } from "../types/generated/RootInfo";
import type { SyncMediaConflict } from "../types/generated/SyncMediaConflict";
import type { SyncMediaConflictChoice } from "../types/generated/SyncMediaConflictChoice";
import type { SyncMediaConflictResolution } from "../types/generated/SyncMediaConflictResolution";

const button = "max-w-full rounded border border-white/10 px-2.5 py-1.5 text-zinc-200 hover:bg-white/[0.07] disabled:opacity-40";
const options = [
  ["keep_local", "保留本地版", "sync-media-keep-local"],
  ["keep_remote", "保留云端版", "sync-media-keep-remote"],
  ["keep_both", "分别保留两版", "sync-media-keep-both"],
] as const satisfies ReadonlyArray<readonly [SyncMediaConflictChoice, string, string]>;

type Resolve = (resolution: SyncMediaConflictResolution) => void;

function ConflictRow({ item, roots, locked, resolve }: {
  item: SyncMediaConflict;
  roots: RootInfo[];
  locked: boolean;
  resolve: Resolve;
}) {
  const [rootId, setRootId] = useState("");
  const [choice, setChoice] = useState<SyncMediaConflictChoice | null>(null);
  const root = roots.find((candidate) => candidate.root_id === rootId);
  const review = root && options.find(([value]) => value === choice);

  return (
    <li data-testid="sync-media-conflict" className="min-w-0 space-y-2 py-2">
      <p className="break-all font-mono text-zinc-100">{item.relative_path}</p>
      <dl className="space-y-1 text-zinc-400">
        <div><dt className="inline">本地候选：</dt><dd className="inline break-all">{item.local_name}</dd></div>
        <div><dt className="inline">云端候选：</dt><dd className="inline break-all">{item.remote_name}</dd></div>
      </dl>
      <label className="block space-y-1">
        <span>目标挂载根</span>
        <select data-testid="sync-media-conflict-root" value={root?.root_id ?? ""} disabled={locked || !roots.length}
          className="w-full min-w-0 rounded border border-white/10 bg-[#18181b] p-1.5 text-zinc-100 disabled:opacity-40"
          onChange={(event) => { setRootId(event.currentTarget.value); setChoice(null); }}>
          <option value="">选择目标挂载根</option>
          {roots.map((candidate) => <option key={candidate.root_id} value={candidate.root_id}>{candidate.display_path}</option>)}
        </select>
      </label>
      {root && <p className="break-all text-zinc-400">目标：{root.display_path}</p>}
      {review ? (
        <div role="group" aria-label="确认处置媒体冲突" className="space-y-2 rounded border border-amber-400/30 bg-amber-400/[0.08] p-2">
          <p className="break-words text-amber-200">
            将{review[1]}并写入选定挂载根，同时更新本地交换目录和云端。成功后会移除用于判定冲突的两份候选文件。
            {review[0] === "keep_remote"
              ? " 如果目标中的原文件经核验确为本地候选版本，将替换为云端版；不会覆盖其他不同内容的文件。"
              : " 目标已有不同文件时不会覆盖。"}
            {review[0] === "keep_both" && " 本地版保留原名，云端版另存为同目录的新文件。"}
          </p>
          <div className="flex flex-wrap gap-2">
            <button type="button" data-testid="sync-media-confirm" className={button} disabled={locked} onClick={() => {
              setChoice(null);
              resolve({ id: item.id, root_id: root.root_id, choice: review[0] });
            }}>确认{review[1]}</button>
            <button type="button" className={button} onClick={() => setChoice(null)}>返回</button>
          </div>
        </div>
      ) : <div className="flex flex-wrap gap-2">
        {options.map(([value, label, testId]) => (
          <button type="button" key={value} data-testid={testId} className={button} disabled={locked || !root}
            onClick={() => setChoice(value)}>{label}</button>
        ))}
      </div>}
    </li>
  );
}

export function SyncMediaConflicts({ items, roots, locked, loading, error, refresh, resolve }: {
  items: SyncMediaConflict[] | null;
  roots: RootInfo[];
  locked: boolean;
  loading: boolean;
  error: string;
  refresh: () => void;
  resolve: Resolve;
}) {
  return (
    <section aria-label="媒体冲突" data-testid="sync-media-conflicts" className="min-w-0 space-y-2 rounded border border-white/[0.08] p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-medium text-zinc-100">媒体冲突{items?.length ? `（${items.length}）` : ""}</h3>
        <button type="button" data-testid="sync-media-conflicts-refresh" className={button} disabled={locked || loading}
          onClick={refresh}>刷新媒体冲突</button>
      </div>
      <p className="text-zinc-400">两端都修改的媒体可在这里选择保留版本。不会自动写入挂载根；即使只有一个挂载根，也需要明确选择。</p>
      {loading && <p role="status" className="text-zinc-400">正在读取媒体冲突…</p>}
      {error && <p role="alert" className="break-words text-red-300">读取媒体冲突失败：{error}</p>}
      {items?.length === 0 && <p className="text-zinc-400">暂无待处理的媒体冲突。</p>}
      {!!items?.length && (
        <>
          {!roots.length && <p className="text-amber-200">请先在主界面挂载用于保留文件的素材目录。</p>}
          <ul className="divide-y divide-white/[0.06]">
            {items.map((item) => <ConflictRow key={item.id} item={item} roots={roots} locked={locked} resolve={resolve} />)}
          </ul>
        </>
      )}
    </section>
  );
}
