// 职责：显示应用回收站记录、恢复动作及永久删除确认。
// 输入：后端生成的 TrashEntry 与加载、恢复、删除、清空回调。
// 输出：单次确认后的永久动作、更新后的记录列表和可读错误提示。
import { File, Folder, RotateCcw, Trash2, TriangleAlert } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { notify } from "../lib/notice";
import { cancelHover } from "../preview/engine";
import type { TrashEntry } from "../types/generated/TrashEntry";
import { btnAccentSm, btnDanger, btnDangerSm, btnOutline, btnOutlineSm } from "./settingsUi";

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
    <section data-testid="trash-view" aria-label="回收站" aria-busy={loading || operating} className="flex min-h-0 flex-1 flex-col bg-ink-0">
      <header className="flex h-11 shrink-0 items-center gap-2.5 border-b border-line bg-ink-1 px-4">
        <Trash2 size={15} className="text-fg-muted" />
        <h1 className="text-[13px] font-medium text-zinc-100">回收站</h1>
        {!loading && !loadError && <span className="rounded-full bg-white/[0.06] px-1.5 text-[11px] tabular-nums text-fg-muted">{entries.length} 项</span>}
        <button type="button" data-testid="trash-clear" disabled={disabled || entries.length === 0}
          onClick={() => setConfirmation({ kind: "clear" })}
          className={`${btnDangerSm} ml-auto border border-red-400/25 hover:border-red-400/40`}>
          清空回收站
        </button>
      </header>
      <div className="min-h-0 flex-1 overflow-auto px-4 py-3">
        {loadError ? <div role="alert" className="flex items-center gap-3 rounded-card border border-red-400/20 bg-red-500/[0.06] px-3 py-2.5 text-[12px] text-red-200">
          <span>{loadError}</span>
          <button type="button" className={`${btnOutlineSm} ml-auto`} onClick={() => void refresh()}>重试</button>
        </div> : !entries.length ? <div className="grid place-items-center gap-3 py-16 text-center">
          <span aria-hidden="true" className="grid size-12 place-items-center rounded-full bg-white/[0.04] text-fg-faint"><Trash2 size={20} /></span>
          <p role="status" className="text-[13px] text-fg-muted">{loading ? "正在读取回收站…" : "回收站为空"}</p>
        </div> : (
          <ul className="divide-y divide-line overflow-hidden rounded-card border border-line bg-ink-1/60" aria-label="已移除的文件夹和素材">
            {entries.map((entry) => (
              <li key={`${entry.root_id}:${entry.trash_id}`} className="group flex flex-wrap items-center gap-3 px-3 py-2.5 transition-colors duration-150 hover:bg-white/[0.03]">
                <span aria-hidden="true" className="grid size-8 shrink-0 place-items-center rounded-ctl bg-white/[0.04] text-fg-muted group-hover:text-zinc-300">
                  {entry.kind === "folder" ? <Folder size={15} /> : <File size={15} />}
                </span>
                <div className="min-w-[7rem] flex-1">
                  <p className="truncate text-[13px] text-zinc-100" title={entry.original_rel_path}>{entry.original_name}</p>
                  <p className="truncate text-[11px] text-fg-muted" title={entry.original_rel_path}>{entry.original_rel_path}</p>
                  <p className="text-[11px] text-fg-faint">{entry.kind === "folder" ? `文件夹 · ${entry.asset_count} 项素材` : "素材"} · <time dateTime={entry.trashed_at} className="tabular-nums">{displayTime(entry.trashed_at)}</time></p>
                </div>
                <button type="button" data-testid="trash-restore" aria-label={`恢复 ${entry.original_name}`} disabled={disabled}
                  className={btnAccentSm}
                  onClick={() => void mutate("恢复", () => onRestore(entry))}><RotateCcw size={13} />恢复</button>
                <button type="button" data-testid="trash-purge" aria-label={`永久删除 ${entry.original_name}`} disabled={disabled}
                  className={btnDangerSm}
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
      className="m-auto w-[min(26rem,90vw)] rounded-dialog bg-ink-2 p-0 text-[12px] text-zinc-300 shadow-dialog backdrop:bg-black/60"
      onCancel={(e) => { e.preventDefault(); onCancel(); }}>
      <div className="flex gap-3.5 px-5 pb-4 pt-5">
        <span aria-hidden="true" className="grid size-9 shrink-0 place-items-center rounded-full bg-red-500/[0.12] text-red-300">
          <TriangleAlert size={17} />
        </span>
        <div className="min-w-0">
          <h2 className="text-[15px] font-semibold text-zinc-50">{title}</h2>
          <p className="mt-1.5 break-all leading-relaxed text-zinc-300">
            {clear ? `将永久删除回收站中的 ${count} 项。` : `将永久删除“${value.entry.original_name}”。`}此操作无法撤销。
          </p>
        </div>
      </div>
      <div className="flex justify-end gap-2 border-t border-line bg-ink-1/50 px-5 py-3">
        <button ref={cancelButton} type="button" className={btnOutline} onClick={onCancel}>取消</button>
        <button type="button" data-testid="trash-confirm-action" className={btnDanger} onClick={onConfirm}>{title}</button>
      </div>
    </dialog>
  );
}
