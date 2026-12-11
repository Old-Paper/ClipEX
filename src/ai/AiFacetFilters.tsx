// 职责：按当前库索引统计渲染内容类型与情绪筛选器。
// 输入：当前范围的计数、已选值与变更回调。
// 输出：可与旧筛选叠加的筛选操作，无网络请求。
import { ChevronDown } from "lucide-react";
import type { AiFacets } from "../types/generated/AiFacets";
import type { AiSearch } from "./useAiSearch";

type Props = Pick<AiSearch, "facets" | "facetsFailed" | "category" | "mood" | "setCategory" | "setMood">;

export function AiFacetFilters({ facets, facetsFailed, category, mood, setCategory, setMood }: Props) {
  if (!facets) return facetsFailed ? <span className="text-[11px] text-zinc-500">无法读取 AI 筛选项</span> : null;
  if (!facets.categories.length && !facets.moods.length && !category && !mood) return null;
  return (
    <div role="group" aria-label="AI 内容筛选" className="flex flex-wrap items-center gap-1.5">
      <FacetSelect kind="category" label="内容类型" value={category} options={facets.categories} onChange={setCategory} />
      <FacetSelect kind="mood" label="情绪" value={mood} options={facets.moods} onChange={setMood} />
    </div>
  );
}

function FacetSelect({ kind, label, value, options, onChange }: {
  kind: "category" | "mood";
  label: string;
  value: string | null;
  options: AiFacets["categories"];
  onChange: (value: string | null) => void;
}) {
  return (
    <span className="group relative inline-flex">
      <select data-testid={`ai-${kind}-filter`} aria-label={`AI ${label}`} title={`${label} · 当前库索引统计`}
        className={`h-7 max-w-40 cursor-pointer appearance-none truncate rounded-ctl pl-2 pr-6 text-[12px] outline-none hover:bg-white/[0.06] hover:text-zinc-100 focus-visible:shadow-[0_0_0_2px_var(--color-accent-ring)] [&>option]:bg-ink-3 [&>option]:text-zinc-200 ${value ? "bg-accent-soft text-sky-100" : "bg-transparent text-zinc-300"}`}
        value={value ?? ""} onChange={(e) => onChange(e.currentTarget.value || null)}>
        <option value="">全部{label}</option>
        {value && !options.some((item) => item.value === value) && <option value={value}>{value} (0)</option>}
        {options.map((item) => <option key={item.value} value={item.value}>{item.value} ({item.count})</option>)}
      </select>
      <ChevronDown size={12} aria-hidden="true" className="pointer-events-none absolute right-1.5 top-1/2 -translate-y-1/2 text-fg-faint group-hover:text-fg-muted" />
    </span>
  );
}
