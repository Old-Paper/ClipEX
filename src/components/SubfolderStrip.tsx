// 职责：在素材虚拟列表之前展示可折叠的直属子文件夹封面网格。
// 输入：缓存封面、当前库和共享拖放高亮信息。
// 输出：进入子文件夹的交互及目标 DOM；不解码原文件。
import { ChevronRight, Folder } from "lucide-react";
import { useId, useState, type ReactNode } from "react";
import type { InboxDrop } from "../hooks/useInboxOrganizer";
import type { Library } from "../hooks/useLibrary";
import { cachedThumbUrl } from "../lib/media";
import type { SubfolderCover } from "../types/generated/SubfolderCover";

import type { FolderMenuTarget } from "./Sidebar";

interface HeaderProps {
  onFolderMenu: (target: FolderMenuTarget) => void;
  lib: Library;
  folders: SubfolderCover[];
  total: number | null;
  thumbSize: number;
  expanded: boolean;
  onToggle: () => void;
  inboxDrop: InboxDrop;
  highlight: string | null;
  searchStatus?: ReactNode;
}

export function AssetBrowseHeader({ lib, onFolderMenu, folders, total, thumbSize, expanded, onToggle, inboxDrop, highlight, searchStatus }: HeaderProps) {
  const id = useId();
  const { rootId, thumbsRoot, crossSearch, rightsAcrossFolders, includeSubfolders, setIncludeSubfolders, selectFolder } = lib;
  return (
    <>
      {searchStatus && <div className="px-3.5 pt-2">{searchStatus}</div>}
      {rootId && folders.length > 0 && (
        <section aria-label="直属子文件夹" className="border-b border-line px-3.5 pb-2.5 pt-1.5">
          <button type="button" aria-expanded={expanded} aria-controls={id} onClick={onToggle}
            className="-ml-1 flex h-7 items-center gap-1.5 rounded-ctl px-1.5 text-[12px] font-medium text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100">
            <ChevronRight size={13} aria-hidden="true" className={`text-fg-faint transition-transform duration-200 ease-out-quint ${expanded ? "rotate-90" : ""}`} /> 子文件夹 <span className="font-normal tabular-nums text-fg-faint">({folders.length.toLocaleString()})</span>
          </button>
          <div id={id} hidden={!expanded}>
            {expanded && (
              <ul className="grid animate-rise-in gap-2.5 pt-1.5" style={{ gridTemplateColumns: `repeat(auto-fill, minmax(min(100%, ${Math.round(thumbSize * 0.66)}px), 1fr))` }}>
                {folders.map((folder) => {
                  const drop = inboxDrop({ rootId, folderPath: folder.rel_dir }, "cover");
                  const active = drop?.["data-inbox-drop-active"] || highlight === folder.rel_dir;
                  const open = () => selectFolder(rootId, folder.rel_dir);
                  return (
                    <li key={folder.rel_dir} className="min-w-0">
                      <button type="button" {...drop} data-cover-root={rootId} data-subfolder-path={folder.rel_dir}
                        data-cover-drop-active={active || undefined} title={folder.rel_dir}
                        className={`group w-full overflow-hidden rounded-card bg-ink-2 text-left transition-[translate,box-shadow,background-color] duration-200 ease-out-quint ${
                          active ? "-translate-y-px shadow-glow ring-2 ring-sky-400" : "ring-1 ring-white/[0.06] hover:-translate-y-px hover:bg-ink-3 hover:ring-white/[0.18]"}`}
                        onContextMenu={(event) => {
                          event.preventDefault();
                          const rect = event.currentTarget.getBoundingClientRect();
                          onFolderMenu({ kind: "context", name: folder.name, location: { rootId, folderPath: folder.rel_dir },
                            x: event.clientX || rect.left, y: event.clientY || rect.bottom });
                        }} onDoubleClick={open} onClick={(event) => { if (event.detail === 0) open(); }}>
                        <CoverImage folder={folder} thumbsRoot={thumbsRoot} />
                        <div className="px-2 pb-1.5 pt-1.5 leading-tight">
                          <div className="truncate text-[12px] text-zinc-100">{folder.name}</div>
                          <div className="mt-0.5 text-[11px] tabular-nums text-fg-muted">{folder.total_count.toLocaleString()} 项</div>
                        </div>
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        </section>
      )}
      <div className="flex min-h-9 items-center justify-between border-b border-line px-3.5 text-[12px] text-zinc-300">
        <h2 className="font-medium text-zinc-200">素材 <span className="font-normal tabular-nums text-fg-faint">(<span data-testid="hit-count">{total?.toLocaleString() ?? "—"}</span>)</span></h2>
        <button type="button" role="switch" aria-checked={includeSubfolders} disabled={!rootId || crossSearch || rightsAcrossFolders}
          data-testid="include-subfolders" onClick={() => setIncludeSubfolders((value) => !value)}
          className={`group flex h-7 items-center gap-2 rounded-ctl px-2 hover:bg-white/[0.06] disabled:pointer-events-none disabled:opacity-45 ${includeSubfolders ? "text-sky-100" : "text-fg-muted hover:text-zinc-200"}`}>
          <span aria-hidden="true" className={`relative h-3.5 w-6 shrink-0 rounded-full transition-colors duration-200 ease-out-quint ${includeSubfolders ? "bg-sky-500" : "bg-white/15"}`}>
            <span className={`absolute left-0.5 top-0.5 size-2.5 rounded-full bg-white shadow-[0_1px_2px_rgb(0_0_0/.4)] transition-transform duration-200 ease-spring ${includeSubfolders ? "translate-x-2.5" : ""}`} />
          </span> 显示子文件夹素材
        </button>
      </div>
    </>
  );
}

function CoverImage({ folder, thumbsRoot }: { folder: SubfolderCover; thumbsRoot: string | null }) {
  const [broken, setBroken] = useState<string | null>(null);
  const url = cachedThumbUrl(thumbsRoot, folder.thumb_rel_path);
  const audio = folder.cover_kind === "waveform";
  return (
    <div className={`grid aspect-[16/9] place-items-center overflow-hidden ${audio ? "waveform-surface" : "bg-ink-1"}`}>
      {url && url !== broken ? (
        <img alt="" draggable={false} loading="lazy" decoding="async" src={url} onError={() => setBroken(url)}
          className={`h-full w-full transition-[scale] duration-[400ms] ease-out-quint group-hover:scale-[1.04] ${audio ? "object-contain" : "object-cover"}`} />
      ) : <Folder className="text-sky-300/45" size={26} strokeWidth={1.4} aria-hidden="true" />}
    </div>
  );
}
