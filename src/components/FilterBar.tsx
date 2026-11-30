// 职责：显示当前路径、多维组合筛选、递归开关和当前结果总数。
// 输入：useLibrary 的范围与筛选状态、分页返回的总数。
// 输出：目录与筛选变更回调；不查询、不重新计数。
import { ChevronRight } from "lucide-react";
import type { Library } from "../hooks/useLibrary";
import { baseName } from "../lib/media";
import { AiFacetFilters } from "../ai/AiFacetFilters";
import type { AiSearch } from "../ai/useAiSearch";
import { ColorFilter } from "./ColorFilter";
import { ClipFilters } from "./ClipFilters";

export function FilterBar({ lib, aiSearch }: { lib: Library; aiSearch: AiSearch }) {
  return (
    <div className="shrink-0 border-b border-white/[0.07] bg-[#1c1c20] px-3">
      <Breadcrumbs lib={lib} />
      <div className="flex min-h-[2.4rem] flex-wrap items-center justify-between gap-x-2 gap-y-1 pb-1.5 pt-0.5">
        <ClipFilters lib={lib} />
        <div className="flex flex-wrap items-center gap-1.5">
          <ColorFilter lib={lib} />
          <AiFacetFilters {...aiSearch} />
        </div>
        <div className="ml-auto flex flex-wrap items-center gap-2">
          {lib.rightsAcrossFolders && <span role="status" className="whitespace-nowrap text-[11px] text-sky-300">已跨目录显示</span>}
          <button type="button" disabled={!lib.hasFilters && !aiSearch.category && !aiSearch.mood}
            onClick={() => { lib.clearFilters(); aiSearch.clearFacets(); }}
            className="whitespace-nowrap rounded px-1 text-[11px] text-sky-300 hover:text-sky-100 disabled:opacity-40">
            重置
          </button>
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
    <nav aria-label="当前路径" data-testid="breadcrumbs" className="flex h-8 min-w-0 items-center gap-0.5">
      {entries.map(({ label, path, rootId }, index) => {
        const current = index === entries.length - 1;
        const title = path ?? (rootId ? root?.display_path : label);
        return (
          <div key={path ?? rootId ?? "all"} className={`flex min-w-0 items-center gap-0.5 ${current ? "shrink-0 max-w-[45%]" : "shrink"}`}>
            {index > 0 && <ChevronRight size={11} className="shrink-0 text-zinc-600" aria-hidden="true" />}
            {current ? (
              <span aria-current="location" title={title} className="min-w-0 truncate px-1 text-[12px] font-medium text-zinc-100">{label}</span>
            ) : (
              <button
                type="button"
                title={title}
                data-crumb-path={path ?? (rootId ? "" : undefined)}
                onClick={() => lib.selectFolder(rootId, path)}
                className="min-w-0 truncate rounded px-1 text-[12px] text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-200"
              >
                {label}
              </button>
            )}
          </div>
        );
      })}
    </nav>
  );
}
