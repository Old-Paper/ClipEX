// 职责：在素材虚拟列表之前展示可折叠的直属子文件夹封面网格。
// 输入：缓存封面、当前库和共享拖放高亮信息。
// 输出：进入子文件夹的交互及目标 DOM；不解码原文件。
import { ChevronDown, ChevronRight, Folder, FolderTree } from "lucide-react";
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
  const Icon = expanded ? ChevronDown : ChevronRight;
  return (
    <>
      {searchStatus && <div className="px-3 pt-2">{searchStatus}</div>}
      {rootId && folders.length > 0 && (
        <section aria-label="直属子文件夹" className="border-b border-white/[0.07] bg-[#1c1c20] px-3 py-1.5">
          <button type="button" aria-expanded={expanded} aria-controls={id} onClick={onToggle}
            className="flex h-7 items-center gap-1.5 rounded px-1 text-xs font-medium text-zinc-300 hover:bg-white/5">
            <Icon size={13} aria-hidden="true" /> 子文件夹 ({folders.length.toLocaleString()})
          </button>
          <div id={id} hidden={!expanded}>
            {expanded && (
              <ul className="grid gap-2 py-1" style={{ gridTemplateColumns: `repeat(auto-fill, minmax(min(100%, ${Math.round(thumbSize * 0.66)}px), 1fr))` }}>
                {folders.map((folder) => {
                  const drop = inboxDrop({ rootId, folderPath: folder.rel_dir }, "cover");
                  const active = drop?.["data-inbox-drop-active"] || highlight === folder.rel_dir;
                  const open = () => selectFolder(rootId, folder.rel_dir);
                  return (
                    <li key={folder.rel_dir} className="min-w-0">
                      <button type="button" {...drop} data-cover-root={rootId} data-subfolder-path={folder.rel_dir}
                        data-cover-drop-active={active || undefined} title={folder.rel_dir}
                        className={`w-full overflow-hidden rounded bg-[#242428] text-center ring-1 ${active ? "ring-2 ring-sky-400" : "ring-white/10 hover:ring-white/30"}`}
                        onContextMenu={(event) => {
                          event.preventDefault();
                          const rect = event.currentTarget.getBoundingClientRect();
                          onFolderMenu({ kind: "context", name: folder.name, location: { rootId, folderPath: folder.rel_dir },
                            x: event.clientX || rect.left, y: event.clientY || rect.bottom });
                        }} onDoubleClick={open} onClick={(event) => { if (event.detail === 0) open(); }}>
                        <CoverImage folder={folder} thumbsRoot={thumbsRoot} />
                        <div className="px-1 py-1.5 text-xs">
                          <div className="truncate text-zinc-200">{folder.name}</div>
                          <div className="text-[10px] tabular-nums text-zinc-400">{folder.total_count.toLocaleString()} 项</div>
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
      <div className="flex min-h-9 items-center justify-between border-b border-white/[0.07] px-3 text-xs text-zinc-300">
        <h2 className="font-medium">素材 <span className="tabular-nums">(<span data-testid="hit-count">{total?.toLocaleString() ?? "—"}</span>)</span></h2>
        <button type="button" role="switch" aria-checked={includeSubfolders} disabled={!rootId || crossSearch || rightsAcrossFolders}
          data-testid="include-subfolders" onClick={() => setIncludeSubfolders((value) => !value)}
          className={`flex items-center gap-1.5 rounded px-2 py-1 disabled:opacity-45 ${includeSubfolders ? "bg-sky-500/15 text-sky-100" : "text-zinc-400"}`}>
          <FolderTree size={12} aria-hidden="true" /> 显示子文件夹素材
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
    <div className={`grid aspect-[16/9] place-items-center overflow-hidden ${audio ? "waveform-surface" : "bg-[#1b1b1f]"}`}>
      {url && url !== broken ? (
        <img alt="" draggable={false} loading="lazy" decoding="async" src={url}
          className={`h-full w-full ${audio ? "object-contain" : "object-cover"}`} onError={() => setBroken(url)} />
      ) : <Folder className="text-sky-300/60" size={24} aria-hidden="true" />}
    </div>
  );
}
