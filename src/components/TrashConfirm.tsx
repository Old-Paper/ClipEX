// 职责：渲染移入回收站的应用内确认模态。
// 输入：待确认文案与用户的确认或取消。
// 输出：模态关闭并回填布尔结果；Escape 与取消均视为拒绝。
import { useEffect, useRef } from "react";
import { settleTrashPrompt, useTrashPrompt } from "../lib/trashPrompt";

export function TrashConfirm() {
  const prompt = useTrashPrompt();
  return prompt ? <TrashConfirmDialog key={prompt.id} title="移入回收站" message={prompt.message} /> : null;
}

function TrashConfirmDialog({ title, message }: { title: string; message: string }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const node = dialog.current;
    if (!node) return;
    node.showModal();
    cancelButton.current?.focus();
    return () => node.close();
  }, []);

  return (
    <dialog ref={dialog} data-testid="trash-move-confirm" aria-label={title}
      className="fixed inset-0 m-auto w-[min(26rem,90vw)] rounded-lg border border-white/15 bg-[#252529] p-4 text-sm text-zinc-100 shadow-xl backdrop:bg-black/55"
      onCancel={(event) => { event.preventDefault(); settleTrashPrompt(false); }}>
      <h2 className="font-semibold">{title}</h2>
      <p className="mt-2 break-all text-zinc-300">{message}</p>
      <p className="mt-1 text-xs text-zinc-500">可在回收站中恢复，不会立即删除磁盘文件。</p>
      <div className="mt-4 flex justify-end gap-2">
        <button ref={cancelButton} type="button" className="rounded px-3 py-1.5 hover:bg-white/10"
          onClick={() => settleTrashPrompt(false)}>取消</button>
        <button type="button" data-testid="trash-move-confirm-action"
          className="rounded bg-amber-700 px-3 py-1.5 text-white hover:bg-amber-600"
          onClick={() => settleTrashPrompt(true)}>{title}</button>
      </div>
    </dialog>
  );
}
