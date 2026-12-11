// 职责：为主动语义检索提供独立操作、发送范围提示与本地回退状态。
// 输入：当前搜索文字和仅由显式动作触发的扩写回执。
// 输出：发送当前查询的按钮与可访问状态，不自行调用 IPC。
import type { KeyboardEvent } from "react";
import { Sparkles, X } from "lucide-react";
import { expansionTerms } from "./searchRules.mjs";
import type { AiSearch } from "./useAiSearch";

function keepSpaceOnButton(event: KeyboardEvent<HTMLButtonElement>) {
  if (event.code === "Space" || event.key === " ") event.stopPropagation();
}

export function runAiSearch(search: AiSearch["semantic"], openSettings: () => void) {
  if (!search.available) return;
  if (!search.enabled) openSettings();
  else if (search.draft && !search.currentPending) void search.run();
}

export function AiSemanticButton({ search, onOpenAiSettings }: { search: AiSearch["semantic"]; onOpenAiSettings: () => void }) {
  if (!search.available) return null;
  return (
    <button type="button" data-testid="ai-semantic-search" disabled={search.enabled && (!search.draft || search.currentPending)}
      title={search.enabled ? "主动发送当前搜索文字到已配置的 AI 服务；不发送素材或备注" : "尚未启用 AI，前往设置"}
      onKeyDown={keepSpaceOnButton} onClick={() => runAiSearch(search, onOpenAiSettings)}
      className={`inline-flex h-6 shrink-0 items-center gap-1 whitespace-nowrap rounded-[5px] px-2 text-[11px] active:scale-[.96] disabled:opacity-40 ${search.enabled ? "bg-accent-soft text-sky-100 hover:bg-sky-400/20" : "text-fg-muted hover:bg-white/[0.06] hover:text-zinc-200"}`}>
      <Sparkles size={12} aria-hidden="true" />AI 搜索
    </button>
  );
}

export function AiSearchPanel({ search, onOpenAiSettings }: { search: AiSearch["semantic"]; onOpenAiSettings: () => void }) {
  if (!search.draft || !(search.handoff || search.outcome || search.currentPending)) return null;
  const { outcome, currentPending } = search;
  const terms = expansionTerms(outcome?.expansion);
  return (
    <div className={`min-w-0 space-y-1 pb-1.5 text-[11px] ${outcome?.degraded ? "text-amber-200" : "text-zinc-400"}`}>
      <p role="status" data-testid="ai-search-status" data-degraded={outcome?.degraded || undefined} className="break-words">
        {currentPending ? "正在扩写查询；仍可查看本地结果。" : outcome?.degraded ? "语义扩写暂不可用，已回退到本地搜索。"
          : search.mode === "ai" ? `AI 语义搜索结果：${search.draft}` : null}
      </p>
      {search.handoff && (
        <button type="button" data-testid="ai-search-handoff" onKeyDown={keepSpaceOnButton}
          onClick={() => runAiSearch(search, onOpenAiSettings)} className="rounded px-1 py-0.5 text-sky-300 hover:bg-white/10">
          本地关键词未命中，改用 AI 搜索
        </button>
      )}
      {search.mode === "ai" && (
        <button type="button" data-testid="ai-return-to-local" onKeyDown={keepSpaceOnButton} onClick={search.clearExpansion}
          className="rounded px-1 py-0.5 text-zinc-300 underline underline-offset-2 hover:bg-white/10 hover:text-white">
          返回本地搜索
        </button>
      )}
      {terms.length > 0 && (
        <ul aria-label="语义扩写词条" className="flex flex-wrap gap-1">
          {terms.map((term) => (
            <li key={term} className="min-w-0 max-w-full">
              <button type="button" data-testid="ai-expansion-chip" aria-label={`移除扩写词：${term}`}
                title={`移除扩写词：${term}`} disabled={search.currentPending} onKeyDown={keepSpaceOnButton}
                onClick={() => search.removeTerm(term)}
                className="inline-flex max-w-full items-center gap-1 rounded-full bg-sky-400/10 px-1.5 py-0.5 text-sky-200 hover:bg-sky-400/20 disabled:opacity-50">
                <span className="truncate">{term}</span><X size={10} className="shrink-0" aria-hidden="true" />
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
