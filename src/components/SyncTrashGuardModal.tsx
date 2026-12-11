// 职责：显示云端备份目录回收站阻断警告。
// 输入：关闭回调；警告使用固定中文文案，不读取账户或目录身份。
// 输出：可用按钮或 Esc 关闭的原生模态弹窗。
import { TriangleAlert } from "lucide-react";
import { useEffect, useRef } from "react";
import { REMOTE_ROOT_TRASHED, syncErrorText } from "../lib/syncText";
import { btnPrimary } from "./settingsUi";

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
      className="fixed inset-0 m-auto max-h-[calc(100vh-2rem)] w-[min(28rem,calc(100vw-2rem))] overflow-auto rounded-dialog bg-ink-2 p-0 text-[12px] text-zinc-300 shadow-dialog backdrop:bg-black/60"
    >
      <div className="flex gap-3.5 px-5 pb-4 pt-5">
        <span aria-hidden="true" className="grid size-9 shrink-0 place-items-center rounded-full bg-amber-400/[0.12] text-amber-300">
          <TriangleAlert size={17} />
        </span>
        <div className="min-w-0">
          <h2 id="sync-trash-title" className="text-[15px] font-semibold text-zinc-50">云端备份目录在回收站</h2>
          <div id="sync-trash-detail" className="mt-2 space-y-2 leading-relaxed">
            <p>{syncErrorText({ code: REMOTE_ROOT_TRASHED })}</p>
            <p className="text-fg-muted">打开 Google Drive 左侧「回收站」 → 右键被移入回收站的目录选择「还原」 → 返回 ClipEX 重试同步。</p>
          </div>
        </div>
      </div>
      <div className="flex justify-end border-t border-line bg-ink-1/50 px-5 py-3">
        <button type="button" autoFocus onClick={onClose} className={btnPrimary}>
          我知道了
        </button>
      </div>
    </dialog>
  );
}
