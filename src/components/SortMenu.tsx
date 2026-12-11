// 职责：展示当前排序并提供方向、字段两组单选项。
// 输入：当前排序偏好与更新回调。
// 输出：用户选择的排序字段与方向。
import { ArrowDown, ArrowUp, Check } from "lucide-react";
import { SORT_LABELS, type BrowseSort } from "../lib/browsePreferences";
import type { AssetSortField } from "../types/generated/AssetSortField";
import { BrowsePopup } from "./BrowsePopup";

const fields = Object.keys(SORT_LABELS) as AssetSortField[];

export function SortMenu({ sort, onChange }: { sort: BrowseSort; onChange: (value: BrowseSort) => void }) {
  const Icon = sort.dir === "asc" ? ArrowUp : ArrowDown;
  const title = `排序：${SORT_LABELS[sort.field]}，${sort.dir === "asc" ? "升序" : "降序"}`;
  return <BrowsePopup name={title} menu label={<>
    <Icon size={13} aria-hidden="true" className="text-fg-muted" /><span className="hidden min-[1100px]:inline">{SORT_LABELS[sort.field]}</span>
  </>}>
    {(close) => <>
      <p aria-hidden="true" className="px-2 pb-1 pt-1.5 text-[11px] font-medium tracking-wide text-fg-faint">方向</p>
      <div role="group" aria-label="排序方向">
        {(["asc", "desc"] as const).map((dir) => <SortOption key={dir} checked={sort.dir === dir}
          label={dir === "asc" ? "升序" : "降序"} onClick={() => { onChange({ ...sort, dir }); close(); }} />)}
      </div>
      <div role="separator" className="mx-1 my-1 border-t border-line" />
      <p aria-hidden="true" className="px-2 pb-1 pt-0.5 text-[11px] font-medium tracking-wide text-fg-faint">字段</p>
      <div role="group" aria-label="排序字段">
        {fields.map((field) => <SortOption key={field} checked={sort.field === field} current={sort.field === field}
          label={SORT_LABELS[field]} onClick={() => { onChange({ ...sort, field }); close(); }} />)}
      </div>
    </>}
  </BrowsePopup>;
}

function SortOption({ label, checked, current, onClick }: {
  label: string; checked: boolean; current?: boolean; onClick: () => void;
}) {
  return <button type="button" role="menuitemradio" tabIndex={-1} aria-checked={checked}
    data-sort-current={current || undefined} onClick={onClick}
    className="flex h-7 w-full items-center gap-2 rounded-[5px] px-2 text-left text-[12px] text-zinc-300 hover:bg-white/[0.07] hover:text-zinc-100 focus:bg-white/[0.07] focus:outline-none aria-checked:text-zinc-100">
    <span className="grid w-3.5 place-items-center text-sky-300">{checked && <Check size={13} strokeWidth={2.4} aria-hidden="true" className="animate-pop-in" />}</span>{label}
  </button>;
}
