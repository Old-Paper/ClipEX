// 职责：呈现品牌标识、双区工作区入口及只卸载挂载关系的确认对话框。
// 输入：已挂载根、活动库、挂载状态和素材网站点。
// 输出：本地库操作、轻量素材网标签和自定义站点表单。
import { useLayoutEffect, useRef, useState } from "react";
import { Folder, Globe, Plus, X } from "lucide-react";
import { AppMark } from "./AppMark";
import type { Library } from "../hooks/useLibrary";
import { baseName } from "../lib/media";
import type { RootInfo } from "../types/generated/RootInfo";

type Props = Pick<Library, "roots" | "rootId" | "activateRoot" | "detachRoot" | "addFolder" | "changingRoots" | "scanning" | "backfillingColors"> & {
  opened: boolean;
  onEnter: () => void;
  onLeave: () => void;
};

const TAB = "group relative flex h-7 shrink-0 items-center rounded-ctl after:pointer-events-none after:absolute after:inset-x-2.5 after:-bottom-[3px] after:h-[2px] after:rounded-full after:bg-sky-400 after:transition-[scale,opacity] after:duration-300 after:ease-spring";

export function WorkspaceTabBar(lib: Props) {
  const [confirm, setConfirm] = useState<RootInfo | null>(null);
  const busy = lib.changingRoots || lib.scanning !== null || lib.backfillingColors;
  const { opened, onLeave } = lib;
  useLayoutEffect(() => {
    if (!opened) return;
    const leave = (event: KeyboardEvent) => {
      if (event.altKey && event.code === "KeyL") { event.preventDefault(); onLeave(); }
    };
    window.addEventListener("keydown", leave);
    return () => window.removeEventListener("keydown", leave);
  }, [opened, onLeave]);
  if (opened) return null;
  return (
    <>
      <div className="flex h-9 shrink-0 items-center gap-2 border-b border-line bg-ink-1 pl-3 pr-2 text-[12px]">
        <div className="flex shrink-0 select-none items-center gap-2 pr-1 text-[13px] font-semibold tracking-[0.02em] text-zinc-100">
          <AppMark size={20} />
          ClipEX
        </div>
        <span aria-hidden="true" className="h-4 w-px shrink-0 bg-line-strong" />
        <nav aria-label="本地素材库" className="flex min-w-0 flex-1 items-center gap-1">
          <div className="flex min-w-0 items-center gap-0.5 overflow-x-auto py-1 [scrollbar-width:none]">
            {lib.roots.map((root) => {
              const name = baseName(root.display_path) || root.display_path;
              const active = root.root_id === lib.rootId;
              return (
                <div key={root.root_id} className={`${TAB} ${active
                  ? "bg-white/[0.06] text-zinc-100 after:scale-x-100 after:opacity-100"
                  : "text-fg-muted after:scale-x-0 after:opacity-0 hover:bg-white/[0.04] hover:text-zinc-200"}`}>
                  <button type="button" data-workspace-root={root.root_id} aria-pressed={active} title={root.display_path}
                    onClick={() => { lib.activateRoot(root.root_id); }}
                    className="flex max-w-48 items-center gap-1.5 rounded-ctl py-1 pl-2.5 pr-1 outline-offset-[-2px]">
                    <Folder size={13} className={`shrink-0 transition-colors ${active ? "text-sky-400" : "text-fg-faint group-hover:text-fg-muted"}`} aria-hidden="true" />
                    <span className="truncate">{name}</span>
                  </button>
                  <button type="button" title="卸载素材库" aria-label={`卸载素材库 ${name}`} disabled={busy}
                    onClick={() => { setConfirm(root); }}
                    className="mr-1 grid size-4 place-items-center rounded-[4px] text-fg-faint opacity-0 hover:bg-white/10 hover:text-zinc-100 focus:opacity-100 group-hover:opacity-100 disabled:pointer-events-none">
                    <X size={11} aria-hidden="true" />
                  </button>
                </div>
              );
            })}
          </div>
          <button type="button" aria-label="挂载素材库" title="挂载本地文件夹" disabled={busy} onClick={() => { void lib.addFolder(); }}
            className="grid size-7 shrink-0 place-items-center rounded-ctl text-fg-muted hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94] disabled:opacity-40">
            <Plus size={15} aria-hidden="true" />
          </button>
        </nav>
        <span role="separator" aria-orientation="vertical" className="h-4 w-px shrink-0 bg-line-strong" />
        <button type="button" onClick={lib.onEnter} data-browser-enter=""
          className="flex h-7 items-center gap-1.5 rounded-ctl border border-line-strong bg-white/[0.03] px-2.5 text-zinc-300 hover:border-line-hover hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.97]">
          <Globe size={13} className="text-sky-400" aria-hidden="true" /> 素材浏览器
        </button>
      </div>
      {confirm && <DetachDialog root={confirm} busy={busy} onClose={() => setConfirm(null)} onDetach={lib.detachRoot} />}
    </>
  );
}

function DetachDialog({ root, busy, onClose, onDetach }: {
  root: RootInfo; busy: boolean; onClose: () => void; onDetach: (id: string) => Promise<void>;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => { dialog.current?.showModal(); }, []);
  return (
    <dialog ref={dialog} aria-labelledby="detach-library-heading" onCancel={(event) => { event.preventDefault(); onClose(); }}
      className="fixed inset-0 m-auto w-[min(26rem,90vw)] rounded-dialog bg-ink-2 p-5 text-[13px] text-zinc-200 shadow-dialog backdrop:bg-black/60">
      <h2 id="detach-library-heading" className="text-[15px] font-semibold text-zinc-100">卸载素材库？</h2>
      <p className="selectable-text my-3 break-all rounded-ctl border border-line bg-ink-0 px-2.5 py-2 font-mono text-[11px] text-fg-muted">{root.display_path}</p>
      <p className="leading-relaxed text-fg-muted">仅从 ClipEX 移除挂载关联，绝不会删除本地文件夹或素材文件。</p>
      <div className="mt-5 flex justify-end gap-2">
        <button type="button" autoFocus onClick={onClose}
          className="h-8 rounded-ctl border border-line-strong bg-white/[0.03] px-3 text-[12px] text-zinc-200 hover:border-line-hover hover:bg-white/[0.06]">取消</button>
        <button type="button" disabled={busy} onClick={() => { onClose(); void onDetach(root.root_id); }}
          className="h-8 rounded-ctl bg-sky-500 px-3 text-[12px] font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97] disabled:opacity-40">确认卸载</button>
      </div>
    </dialog>
  );
}
