// 职责：呈现双区工作区入口及只卸载挂载关系的确认对话框。
// 输入：已挂载根、活动库、挂载状态和素材网站点。
// 输出：本地库操作、轻量素材网标签和自定义站点表单。
import { useLayoutEffect, useRef, useState } from "react";
import { Folder, Plus, X } from "lucide-react";
import type { Library } from "../hooks/useLibrary";
import { baseName } from "../lib/media";
import { PortalCustomSiteForm, PortalSiteMenu, PortalTabButtons } from "../portal/PortalTabs";
import type { PortalWorkspace } from "../portal/usePortalWorkspace";
import type { PortalSite } from "../types/generated/PortalSite";
import type { RootInfo } from "../types/generated/RootInfo";

type Props = Pick<Library, "roots" | "rootId" | "activateRoot" | "detachRoot" | "addFolder" | "changingRoots" | "scanning" | "backfillingColors"> & {
  portal: PortalWorkspace;
  onOpenSite: (site: PortalSite) => void;
  onCloseSite: () => void;
};

export function WorkspaceTabBar(lib: Props) {
  const [panel, setPanel] = useState<"catalog" | "custom" | null>(null);
  const [confirm, setConfirm] = useState<RootInfo | null>(null);
  const busy = lib.changingRoots || lib.scanning !== null || lib.backfillingColors;
  const closePortal = () => { setPanel(null); lib.onCloseSite(); };
  const selectPortal = (site: PortalSite) => { setPanel(null); lib.onOpenSite(site); };
  return (
    <>
      <div className="flex h-9 shrink-0 items-center gap-2 border-b border-white/[0.08] bg-[#161619] px-2 text-[12px]">
        <nav aria-label="本地素材库" className="flex min-w-0 flex-1 items-center gap-1">
          <div className="flex min-w-0 items-center gap-1 overflow-x-auto [scrollbar-width:thin]">
            {lib.roots.map((root) => {
              const name = baseName(root.display_path) || root.display_path;
              const active = root.root_id === lib.rootId && lib.portal.site === null;
              return (
                <div key={root.root_id} className={`group flex h-7 shrink-0 items-center rounded ${active ? "bg-[#2b303b] text-sky-100" : "text-zinc-300 hover:bg-white/[0.05]"}`}>
                  <button type="button" data-workspace-root={root.root_id} aria-pressed={active} title={root.display_path}
                    onClick={() => { closePortal(); lib.activateRoot(root.root_id); }}
                    className="flex max-w-48 items-center gap-1.5 py-1 pl-2 pr-1 outline-offset-[-2px]">
                    <Folder size={14} className="shrink-0 text-sky-400" aria-hidden="true" />
                    <span className="truncate">{name}</span>
                  </button>
                  <button type="button" title="卸载素材库" aria-label={`卸载素材库 ${name}`} disabled={busy}
                    onClick={() => { closePortal(); setConfirm(root); }}
                    className="mr-1 rounded p-0.5 text-zinc-400 opacity-0 hover:bg-white/10 hover:text-zinc-100 focus:opacity-100 group-hover:opacity-100 disabled:pointer-events-none">
                    <X size={12} aria-hidden="true" />
                  </button>
                </div>
              );
            })}
          </div>
          <button type="button" aria-label="挂载素材库" title="挂载本地文件夹" disabled={busy} onClick={() => { closePortal(); void lib.addFolder(); }}
            className="grid size-7 shrink-0 place-items-center rounded text-zinc-300 hover:bg-white/[0.08] disabled:opacity-40">
            <Plus size={16} aria-hidden="true" />
          </button>
        </nav>
        <span role="separator" aria-orientation="vertical" className="h-5 w-px shrink-0 bg-white/20" />
        <PortalTabButtons workspace={lib.portal} menuOpen={panel !== null}
          onToggleMenu={() => setPanel((current) => current ? null : "catalog")} onOpen={selectPortal} />
      </div>
      {panel && <PortalSiteMenu workspace={lib.portal} editing={panel === "custom"}
        onEdit={() => setPanel((current) => current === "custom" ? "catalog" : "custom")} onClose={() => setPanel(null)}
        onOpen={(site) => {
          lib.portal.addTab(site.id);
          if (lib.portal.site?.id === site.id) setPanel(null);
          else selectPortal(site);
        }} />}
      {panel === "custom" && <PortalCustomSiteForm addSite={lib.portal.addSite} onClose={() => setPanel(null)} />}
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
      className="fixed inset-0 m-auto w-[min(26rem,90vw)] rounded-lg border border-white/15 bg-[#252529] p-4 text-sm text-zinc-100 shadow-xl backdrop:bg-black/55">
      <h2 id="detach-library-heading" className="font-semibold">卸载素材库？</h2>
      <p className="my-2 break-all text-zinc-300">{root.display_path}</p>
      <p>仅从 ClipEX 移除挂载关联，绝不会删除本地文件夹或素材文件。</p>
      <div className="mt-4 flex justify-end gap-2">
        <button type="button" autoFocus onClick={onClose} className="rounded bg-white/10 px-3 py-1.5 hover:bg-white/15">取消</button>
        <button type="button" disabled={busy} onClick={() => { onClose(); void onDetach(root.root_id); }}
          className="rounded bg-sky-900 px-3 py-1.5 hover:bg-sky-800 disabled:opacity-40">确认卸载</button>
      </div>
    </dialog>
  );
}
