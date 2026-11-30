// 职责：呈现时长范围和单位，反馈无效区间。
// 输入：时长草稿及更新回调。
// 输出：保留物理时长的单位切换和范围更新。
import { changeDurationUnit, durationBounds, type DurationDraft } from "../lib/browseFilters";
import { BrowsePopup } from "./BrowsePopup";

export function FilterDuration({ value, onChange }: { value: DurationDraft; onChange: (value: DurationDraft) => void }) {
  const { min, max, invalid } = durationBounds(value);
  const active = !invalid && (min !== null || max !== null);
  return <BrowsePopup name="时长区间" label={<>时长区间{active && <span className="text-sky-300">1</span>}
    {invalid && <span className="text-amber-300" aria-label="时长区间无效">!</span>}</>}>
    {() => <div className="grid gap-2 p-1">
      {(["min", "max"] as const).map((key) => <label key={key} className="flex items-center gap-2">
        <span className="shrink-0">{key === "min" ? "最小" : "最大"}</span>
        <input className="min-w-0 flex-1 rounded bg-black/25 px-1 py-0.5" type="number" min={0} step="any"
          aria-invalid={invalid} value={value[key]} onChange={(event) => onChange({ ...value, [key]: event.currentTarget.value })} />
      </label>)}
      <label className="flex items-center gap-2">单位
        <select className="rounded bg-[#17171b] px-1" value={value.unit} onChange={(event) => {
          onChange(changeDurationUnit(value, event.currentTarget.value === "minutes" ? "minutes" : "seconds"));
        }}><option value="seconds">秒</option><option value="minutes">分</option></select>
      </label>
      {invalid && <p className="text-amber-300" role="status">请输入有效时长，且最小值不能大于最大值。</p>}
    </div>}
  </BrowsePopup>;
}
