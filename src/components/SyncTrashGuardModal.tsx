// 职责：显示云端备份目录回收站阻断警告。
// 输入：关闭回调；警告使用固定中文文案，不读取账户或目录身份。
// 输出：可用按钮或 Esc 关闭的原生模态弹窗。
import { useEffect, useRef } from "react";
import { REMOTE_ROOT_TRASHED, syncErrorText } from "../lib/syncText";

export function SyncTrashGuardModal({ onClose }: { onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const element = dialog.current;
    if (!element) return;
    element.showModal();
    return () => element.close();
  }, []);

  return (
    <dialog
      ref={dialog}
      role="alertdialog"
      aria-labelledby="sync-trash-title"
      aria-describedby="sync-trash-detail"
      onCancel={(event) => { event.preventDefault(); onClose(); }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Escape") {
          event.preventDefault();
          onClose();
        }
      }}
      className="fixed inset-0 m-auto max-h-[calc(100vh-2rem)] w-[min(28rem,calc(100vw-2rem))] overflow-auto rounded-lg border border-amber-400/30 bg-[#202024] p-5 text-sm text-zinc-200 shadow-2xl backdrop:bg-black/65"
    >
      <h2 id="sync-trash-title" className="font-semibold text-amber-300">云端备份目录在回收站</h2>
      <div id="sync-trash-detail" className="mt-3 space-y-2">
        <p>{syncErrorText({ code: REMOTE_ROOT_TRASHED })}</p>
        <p>打开 Google Drive 左侧「回收站」 → 右键被移入回收站的目录选择「还原」 → 返回 ClipEX 重试同步。</p>
      </div>
      <div className="mt-4 flex justify-end">
        <button type="button" autoFocus onClick={onClose} className="rounded bg-amber-300 px-3 py-1.5 font-medium text-zinc-950 hover:bg-amber-200">
          我知道了
        </button>
      </div>
    </dialog>
  );
}
