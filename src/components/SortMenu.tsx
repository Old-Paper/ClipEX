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
    <Icon size={13} aria-hidden="true" /><span>{SORT_LABELS[sort.field]}</span>
  </>}>
    {(close) => <>
      <div role="group" aria-label="排序方向">
        {(["asc", "desc"] as const).map((dir) => <SortOption key={dir} checked={sort.dir === dir}
          label={dir === "asc" ? "升序" : "降序"} onClick={() => { onChange({ ...sort, dir }); close(); }} />)}
      </div>
      <div role="separator" className="my-1 border-t border-white/10" />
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
    className="flex w-full items-center gap-2 rounded px-2 py-1 text-left hover:bg-white/10 focus:bg-sky-950 focus:outline-none">
    <span className="w-3.5 text-sky-300">{checked && <Check size={13} aria-hidden="true" />}</span>{label}
  </button>;
}
