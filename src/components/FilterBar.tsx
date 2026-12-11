// 职责：显示当前路径、多维组合筛选、递归开关和当前结果总数。
// 输入：useLibrary 的范围与筛选状态、分页返回的总数。
// 输出：目录与筛选变更回调；不查询、不重新计数。
import { ChevronRight, Library as LibraryIcon, RotateCcw } from "lucide-react";
import type { Library } from "../hooks/useLibrary";
import { baseName } from "../lib/media";
import { AiFacetFilters } from "../ai/AiFacetFilters";
import type { AiSearch } from "../ai/useAiSearch";
import { ColorFilter } from "./ColorFilter";
import { ClipFilters } from "./ClipFilters";

export function FilterBar({ lib, aiSearch }: { lib: Library; aiSearch: AiSearch }) {
  const canReset = lib.hasFilters || !!aiSearch.category || !!aiSearch.mood;
  return (
    <div className="shrink-0 border-b border-line bg-ink-0 px-3">
      <div className="flex min-w-0 items-center gap-2">
        <Breadcrumbs lib={lib} />
        <div className="ml-auto flex shrink-0 items-center gap-2">
          {lib.rightsAcrossFolders && <span role="status" className="animate-pop-in whitespace-nowrap rounded-full bg-accent-soft px-2 text-[11px] leading-5 text-sky-200">已跨目录显示</span>}
          <button type="button" disabled={!canReset}
            onClick={() => { lib.clearFilters(); aiSearch.clearFacets(); }}
            className="group flex h-7 items-center gap-1 whitespace-nowrap rounded-ctl px-2 text-[12px] text-sky-300 hover:bg-accent-soft hover:text-sky-100 disabled:pointer-events-none disabled:text-fg-faint">
            <RotateCcw size={12} aria-hidden="true" className="transition-transform duration-500 ease-out-quint group-hover:-rotate-180" />
            重置
          </button>
        </div>
      </div>
      <div className="flex min-h-9 flex-wrap items-center gap-x-2 gap-y-1 pb-1.5">
        <ClipFilters lib={lib} />
        <div className="flex flex-wrap items-center gap-1">
          <ColorFilter lib={lib} />
          <AiFacetFilters {...aiSearch} />
        </div>
      </div>
    </div>
  );
}

function Breadcrumbs({ lib }: { lib: Library }) {
  const root = lib.roots.find((item) => item.root_id === lib.rootId);
  const parts = lib.folderRelPath?.split("/") ?? [];
  const entries: { label: string; path: string | null; rootId: string | null }[] = [
    { label: lib.crossSearch ? "全部库 · 搜索范围" : "全部素材", path: null, rootId: null },
  ];
  if (root && !lib.crossSearch) {
    entries.push({ label: baseName(root.display_path), path: null, rootId: root.root_id });
    let path = "";
    for (const part of parts) {
      path = path ? `${path}/${part}` : part;
      entries.push({ label: part, path, rootId: root.root_id });
    }
  }

  return (
    <nav aria-label="当前路径" data-testid="breadcrumbs" className="flex h-9 min-w-0 flex-1 items-center gap-0.5">
      {entries.map(({ label, path, rootId }, index) => {
        const current = index === entries.length - 1;
        const title = path ?? (rootId ? root?.display_path : label);
        return (
          <div key={path ?? rootId ?? "all"} className={`flex min-w-0 items-center gap-0.5 ${current ? "shrink-0 max-w-[45%] animate-rise-in" : "shrink"}`}>
            {index > 0 && <ChevronRight size={12} className="shrink-0 text-fg-faint" aria-hidden="true" />}
            {current ? (
              <span aria-current="location" title={title} className="flex min-w-0 items-center gap-1.5 truncate px-1.5 text-[13px] font-semibold text-zinc-100">
                {index === 0 && <LibraryIcon size={13} className="shrink-0 text-sky-400" aria-hidden="true" />}
                <span className="truncate">{label}</span>
              </span>
            ) : (
              <button
                type="button"
                title={title}
                data-crumb-path={path ?? (rootId ? "" : undefined)}
                onClick={() => lib.selectFolder(rootId, path)}
                className="flex h-6 min-w-0 items-center gap-1.5 truncate rounded-[5px] px-1.5 text-[13px] text-fg-muted hover:bg-white/[0.06] hover:text-zinc-100"
              >
                {index === 0 && <LibraryIcon size={13} className="shrink-0" aria-hidden="true" />}
                <span className="truncate">{label}</span>
              </button>
            )}
          </div>
        );
      })}
    </nav>
  );
}
