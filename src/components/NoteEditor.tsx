// 职责：编辑当前素材备注，500ms 防抖并在失焦或卸载时立即入写队列。
// 输入：素材 ID、已读取正文、聚焦请求和保存回调。
// 输出：带持久化状态的文本区，以及按原始 ID 分发的保存回执。
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { pendingNoteDraft, rememberNoteDraft, writeNote } from "../hooks/noteWrites";
import { notify } from "../lib/notice";
import type { NoteSaveResult } from "../types/generated/NoteSaveResult";

interface Props {
  id: string;
  initial: string;
  focusRequest: { id: string } | null;
  onSaved: (id: string, result: NoteSaveResult) => void;
}

// Parent keys this editor by asset ID. Layout cleanup queues writes before the next detail read.
export function NoteEditor({ id, initial, focusRequest, onSaved }: Props) {
  const [body, setBody] = useState(() => pendingNoteDraft(id) ?? initial);
  const [status, setStatus] = useState("");
  const draft = useRef<{ body: string } | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const generation = useRef(0);
  const mounted = useRef(false);
  const composing = useRef(false);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const saved = useRef(onSaved);
  useLayoutEffect(() => { saved.current = onSaved; }, [onSaved]);

  const flush = useCallback(() => {
    window.clearTimeout(timer.current);
    const next = draft.current;
    if (!next) return;
    draft.current = null;
    const seq = generation.current;
    if (mounted.current) setStatus("保存中…");
    void writeNote(id, next).then((result) => {
      saved.current(id, result);
      if (mounted.current && seq === generation.current) setStatus("已保存");
    }, (error) => {
      if (mounted.current && seq === generation.current) {
        draft.current = next;
        setStatus("保存失败");
      }
      notify(`备注保存失败：${errorText(error)}`, "error");
    });
  }, [id]);

  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      flush();
    };
  }, [flush]);
  useLayoutEffect(() => {
    if (focusRequest?.id === id) textarea.current?.focus();
  }, [focusRequest, id]);

  function change(next: string) {
    setBody(next);
    draft.current = rememberNoteDraft(id, next);
    generation.current += 1;
    setStatus("待保存");
    window.clearTimeout(timer.current);
    if (!composing.current) timer.current = window.setTimeout(flush, 500);
  }

  return (
    <section aria-label="备注编辑">
      <label className="flex items-center justify-between gap-2 text-[11px] text-zinc-300" htmlFor="asset-note">
        备注 <span role="status" className="text-[10px] text-zinc-500">{status}</span>
      </label>
      <textarea id="asset-note" ref={textarea} rows={3} value={body} placeholder="添加素材备注…"
        onChange={(e) => change(e.currentTarget.value)} onBlur={flush}
        onCompositionStart={() => { composing.current = true; window.clearTimeout(timer.current); }}
        onCompositionEnd={(e) => { composing.current = false; change(e.currentTarget.value); }}
        className="mt-1 block min-h-14 w-full resize-y rounded border border-white/[0.09] bg-black/15 px-2 py-1.5 text-[11px] text-zinc-200 outline-none focus:border-sky-500/60" />
    </section>
  );
}
