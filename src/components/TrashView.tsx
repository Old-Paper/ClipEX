// 职责：显示应用回收站记录、恢复动作及永久删除确认。
// 输入：后端生成的 TrashEntry 与加载、恢复、删除、清空回调。
// 输出：单次确认后的永久动作、更新后的记录列表和可读错误提示。
import { Folder, RotateCcw, Trash2 } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { notify } from "../lib/notice";
import { cancelHover } from "../preview/engine";
import type { TrashEntry } from "../types/generated/TrashEntry";

interface Props {
  load: () => Promise<TrashEntry[]>;
  onRestore: (entry: TrashEntry) => Promise<unknown>;
  onPurge: (entry: TrashEntry) => Promise<unknown>;
  onClear: () => Promise<unknown>;
}

type Confirmation = { kind: "clear" } | { kind: "purge"; entry: TrashEntry };
const dateTime = new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium", timeStyle: "short" });

function displayTime(text: string) {
  const date = new Date(text);
  return Number.isNaN(date.getTime()) ? text : dateTime.format(date);
}

export function TrashView({ load, onRestore, onPurge, onClear }: Props) {
  const [entries, setEntries] = useState<TrashEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [operating, setOperating] = useState(false);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const pending = useRef(false);
  const generation = useRef(0);
  const loadRef = useRef(load);
  loadRef.current = load;

  const refresh = useCallback(async () => {
    const request = ++generation.current;
    setLoading(true);
    setLoadError(null);
    try {
      const next = await loadRef.current();
      if (request === generation.current) setEntries(next);
    } catch (error) {
      if (request === generation.current) setLoadError(`无法读取回收站：${errorText(error)}`);
    } finally {
      if (request === generation.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    cancelHover();
    void refresh();
    return () => { generation.current++; };
  }, [refresh]);

  async function mutate(label: string, action: () => Promise<unknown>) {
    if (pending.current) return;
    pending.current = true;
    setOperating(true);
    const request = generation.current;
    try {
      await action();
    } catch (error) {
      notify(`${label}失败：${errorText(error)}`, "error");
    } finally {
      if (request === generation.current) await refresh();
      pending.current = false;
      setOperating(false);
    }
  }

  const disabled = loading || operating || !!loadError;
  return (
    <section data-testid="trash-view" aria-label="回收站" aria-busy={loading || operating} className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-wrap items-center gap-3 border-b border-white/[0.07] px-4 py-3">
        <Trash2 size={16} className="text-zinc-400" />
        <h1 className="font-medium">回收站</h1>
        {!loading && !loadError && <span className="text-xs text-zinc-400">{entries.length} 项</span>}
        <button type="button" data-testid="trash-clear" disabled={disabled || entries.length === 0}
          onClick={() => setConfirmation({ kind: "clear" })}
          className="ml-auto rounded border border-red-400/25 px-2.5 py-1.5 text-xs text-red-200 hover:bg-red-400/15 disabled:opacity-40">
          清空回收站
        </button>
      </header>
      <div className="min-h-0 flex-1 overflow-auto p-4">
        {loadError ? <div role="alert" className="flex items-center gap-3 text-sm text-red-200">
          <span>{loadError}</span>
          <button type="button" className="underline" onClick={() => void refresh()}>重试</button>
        </div> : !entries.length ? <p role="status" className="py-6 text-center text-sm text-zinc-400">{loading ? "正在读取回收站…" : "回收站为空"}</p> : (
          <ul className="space-y-1" aria-label="已移除的文件夹和素材">
            {entries.map((entry) => (
              <li key={`${entry.root_id}:${entry.trash_id}`} className="flex flex-wrap items-center gap-2 rounded border border-white/[0.07] bg-white/[0.025] p-2.5">
                <Folder size={16} className="shrink-0 text-zinc-400" aria-hidden="true" />
                <div className="min-w-[7rem] flex-1">
                  <p className="truncate text-sm text-zinc-200" title={entry.original_rel_path}>{entry.original_name}</p>
                  <p className="truncate text-xs text-zinc-400" title={entry.original_rel_path}>{entry.original_rel_path}</p>
                  <p className="text-[11px] text-zinc-500">{entry.kind === "folder" ? `文件夹 · ${entry.asset_count} 项素材` : "素材"} · <time dateTime={entry.trashed_at}>{displayTime(entry.trashed_at)}</time></p>
                </div>
                <button type="button" data-testid="trash-restore" aria-label={`恢复 ${entry.original_name}`} disabled={disabled}
                  className="flex items-center gap-1 rounded px-2 py-1.5 text-xs text-sky-200 hover:bg-sky-400/10 disabled:opacity-40"
                  onClick={() => void mutate("恢复", () => onRestore(entry))}><RotateCcw size={13} />恢复</button>
                <button type="button" data-testid="trash-purge" aria-label={`永久删除 ${entry.original_name}`} disabled={disabled}
                  className="rounded px-2 py-1.5 text-xs text-red-200 hover:bg-red-400/10 disabled:opacity-40"
                  onClick={() => setConfirmation({ kind: "purge", entry })}>永久删除</button>
              </li>
            ))}
          </ul>
        )}
      </div>
      {confirmation && <TrashConfirmation value={confirmation} count={entries.length} onCancel={() => setConfirmation(null)}
        onConfirm={() => {
          setConfirmation(null);
          if (confirmation.kind === "clear") void mutate("清空回收站", onClear);
          else void mutate("永久删除", () => onPurge(confirmation.entry));
        }} />}
    </section>
  );
}

function TrashConfirmation({ value, count, onCancel, onConfirm }: {
  value: Confirmation;
  count: number;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const node = dialog.current;
    if (!node) return;
    node.showModal();
    cancelButton.current?.focus();
    return () => node.close();
  }, []);

  const clear = value.kind === "clear";
  const title = clear ? "清空回收站" : "永久删除";
  return (
    <dialog ref={dialog} data-testid="trash-confirm" aria-label={title}
      className="m-auto w-[min(26rem,90vw)] rounded-lg border border-white/10 bg-[#242428] p-4 text-zinc-100 shadow-xl backdrop:bg-black/60"
      onCancel={(e) => { e.preventDefault(); onCancel(); }}>
      <h2 className="font-medium">{title}</h2>
      <p className="mt-2 break-all text-sm text-zinc-300">
        {clear ? `将永久删除回收站中的 ${count} 项。` : `将永久删除“${value.entry.original_name}”。`}此操作无法撤销。
      </p>
      <div className="mt-4 flex justify-end gap-2">
        <button ref={cancelButton} type="button" className="rounded px-3 py-1.5 text-sm hover:bg-white/10" onClick={onCancel}>取消</button>
        <button type="button" data-testid="trash-confirm-action" className="rounded bg-red-700 px-3 py-1.5 text-sm text-white hover:bg-red-600" onClick={onConfirm}>{title}</button>
      </div>
    </dialog>
  );
}
