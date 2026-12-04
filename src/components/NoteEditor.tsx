// 职责：编辑当前素材备注，防抖保存并提供并发冲突处置。
// 输入：同一详情快照中的正文、基线、聚焦请求与保存回调。
// 输出：带保存状态的文本区，以及不丢稿的冲突对照与操作。
import { useCallback, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { errorText } from "../api/ipc";
import { openNoteSession } from "../hooks/noteWriteSession";
import type { NoteConflict } from "../hooks/noteWrites";
import type { NoteSaveResult } from "../types/generated/NoteSaveResult";

interface Props {
  id: string;
  initial: string;
  initialUpdatedAt: number | null;
  focusRequest: { id: string } | null;
  onSaved: (id: string, result: NoteSaveResult) => void;
}

const STATUS = { idle: "", dirty: "待保存", saving: "保存中…", saved: "已保存", failed: "保存失败" };
const BUTTON = "rounded border border-white/15 px-1.5 py-1 text-left text-zinc-200 hover:bg-white/10";

type Resolution = "merge" | "overwrite" | "adopt";

// The parent keys the inspector by asset ID. An open draft keeps its original baseline on refresh.
export function NoteEditor({ id, initial, initialUpdatedAt, focusRequest, onSaved }: Props) {
  const [session] = useState(() => openNoteSession(id, initial, initialUpdatedAt));
  const state = useSyncExternalStore(session.subscribe, session.snapshot);
  const timer = useRef<number | undefined>(undefined);
  const composing = useRef(false);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const saved = useRef(onSaved);
  useLayoutEffect(() => { saved.current = onSaved; }, [onSaved]);

  const flush = useCallback(() => {
    window.clearTimeout(timer.current);
    void session.flush(saved.current);
  }, [session]);

  useLayoutEffect(() => {
    window.addEventListener("pagehide", flush);
    return () => {
      window.removeEventListener("pagehide", flush);
      flush();
    };
  }, [flush]);
  useLayoutEffect(() => {
    if (focusRequest?.id === id) textarea.current?.focus();
  }, [focusRequest, id]);
  useLayoutEffect(() => {
    if (state.conflict) window.clearTimeout(timer.current);
  }, [state.conflict]);

  function change(next: string) {
    session.change(next);
    window.clearTimeout(timer.current);
    const { conflict, manual } = session.snapshot();
    if (!composing.current && !conflict && !manual) timer.current = window.setTimeout(flush, 500);
  }

  function resolve(action: Resolution) {
    void session.resolve(action, saved.current);
    if (action === "merge") textarea.current?.focus();
  }

  const overwriting = !!state.conflict && state.phase === "saving";
  const status = overwriting ? "正在提交覆盖…" : state.conflict ? "冲突 · 自动保存已暂停" : state.manual ? "待手动保存" : STATUS[state.phase];
  return (
    <section aria-label="备注编辑">
      <label className="flex items-center justify-between gap-2 text-[11px] text-zinc-300" htmlFor="asset-note">
        备注 <span role="status" className="text-[10px] text-zinc-400">{status}</span>
      </label>
      <textarea id="asset-note" ref={textarea} rows={3} value={state.body} readOnly={overwriting} placeholder="添加素材备注…"
        onChange={(e) => change(e.currentTarget.value)} onBlur={flush}
        onCompositionStart={() => { composing.current = true; window.clearTimeout(timer.current); }}
        onCompositionEnd={(e) => { composing.current = false; change(e.currentTarget.value); }}
        className="mt-1 block min-h-14 w-full resize-y rounded border border-white/[0.09] bg-black/15 px-2 py-1.5 text-[11px] text-zinc-200 outline-none focus:border-sky-500/60" />
      {state.conflict && <ConflictPanel local={state.body} remote={state.conflict} disabled={overwriting} onResolve={resolve} />}
      {state.phase === "failed" && <p role="alert" className="mt-1 break-words text-[11px] text-amber-300">{errorText(state.error)}</p>}
      {!state.conflict && (state.manual || state.phase === "failed") && (
        <button type="button" onClick={() => void session.flush(saved.current, true)} onKeyDown={retainSpace}
          className={`mt-1 text-[11px] ${BUTTON}`}>
          {state.phase === "failed" ? "重试保存" : "保存草稿"}
        </button>
      )}
    </section>
  );
}

function ConflictPanel({ local, remote, disabled, onResolve }: { local: string; remote: NoteConflict; disabled: boolean; onResolve: (action: Resolution) => void }) {
  return (
    <div className="mt-1.5 space-y-1.5 rounded border border-amber-400/30 bg-amber-400/5 p-1.5 text-[11px]">
      <p className="text-amber-200">其他写入已更新备注。两稿均已保留，请选择如何处理。</p>
      <div className="grid grid-cols-2 gap-1">
        <DraftPreview title="我的草稿" body={local} />
        <DraftPreview title="最新版本" body={remote.body} />
      </div>
      <div className="flex flex-wrap gap-1">
        <button type="button" onKeyDown={retainSpace} disabled={disabled} className={`${BUTTON} disabled:opacity-50`} onClick={() => onResolve("merge")}>合并两稿</button>
        <button type="button" onKeyDown={retainSpace} disabled={disabled} className={`${BUTTON} disabled:opacity-50`} onClick={() => onResolve("overwrite")}>覆盖为我的草稿</button>
        <button type="button" onKeyDown={retainSpace} disabled={disabled} className={`${BUTTON} disabled:opacity-50`} onClick={() => onResolve("adopt")}>采用最新版本</button>
      </div>
    </div>
  );
}

function DraftPreview({ title, body }: { title: string; body: string }) {
  return (
    <div className="min-w-0 rounded bg-black/20 p-1 text-zinc-300">
      <p className="font-medium">{title}</p>
      <pre tabIndex={0} aria-label={title} className="mt-0.5 max-h-28 overflow-y-auto whitespace-pre-wrap break-words font-sans">{body || "（空备注）"}</pre>
    </div>
  );
}

function retainSpace(event: KeyboardEvent<HTMLButtonElement>) {
  if (event.code === "Space" || event.key === " ") event.stopPropagation();
}
