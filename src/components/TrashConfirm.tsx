// 职责：渲染移入回收站的应用内确认模态。
// 输入：待确认文案与用户的确认或取消。
// 输出：模态关闭并回填布尔结果；Escape 与取消均视为拒绝。
import { Trash2 } from "lucide-react";
import { useEffect, useRef } from "react";
import { settleTrashPrompt, useTrashPrompt } from "../lib/trashPrompt";
import { btnDanger, btnOutline } from "./settingsUi";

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
      className="fixed inset-0 m-auto w-[min(26rem,90vw)] rounded-dialog bg-ink-2 p-0 text-[12px] text-zinc-300 shadow-dialog backdrop:bg-black/60"
      onCancel={(event) => { event.preventDefault(); settleTrashPrompt(false); }}>
      <div className="flex gap-3.5 px-5 pb-4 pt-5">
        <span aria-hidden="true" className="grid size-9 shrink-0 place-items-center rounded-full bg-red-500/[0.12] text-red-300">
          <Trash2 size={16} />
        </span>
        <div className="min-w-0">
          <h2 className="text-[15px] font-semibold text-zinc-50">{title}</h2>
          <p className="mt-1.5 break-all leading-relaxed text-zinc-300">{message}</p>
          <p className="mt-1 text-[11px] text-fg-faint">可在回收站中恢复，不会立即删除磁盘文件。</p>
        </div>
      </div>
      <div className="flex justify-end gap-2 border-t border-line bg-ink-1/50 px-5 py-3">
        <button ref={cancelButton} type="button" className={btnOutline}
          onClick={() => settleTrashPrompt(false)}>取消</button>
        <button type="button" data-testid="trash-move-confirm-action"
          className={btnDanger}
          onClick={() => settleTrashPrompt(true)}>{title}</button>
      </div>
    </dialog>
  );
}
