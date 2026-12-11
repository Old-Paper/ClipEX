// 职责：呈现时长范围和单位，反馈无效区间。
// 输入：时长草稿及更新回调。
// 输出：保留物理时长的单位切换和范围更新。
import { changeDurationUnit, durationBounds, type DurationDraft } from "../lib/browseFilters";
import { BrowsePopup } from "./BrowsePopup";
import { COUNT_BADGE, FIELD } from "./menuControls";

export function FilterDuration({ value, onChange }: { value: DurationDraft; onChange: (value: DurationDraft) => void }) {
  const { min, max, invalid } = durationBounds(value);
  const active = !invalid && (min !== null || max !== null);
  return <BrowsePopup name="时长区间" label={<>时长区间{active && <span className={`${COUNT_BADGE} animate-pop-in`}>1</span>}
    {invalid && <span className="grid size-4 place-items-center rounded-full bg-amber-400/20 text-[10px] font-semibold text-amber-200" aria-label="时长区间无效">!</span>}</>}>
    {() => <div className="grid w-52 gap-2 p-2 text-[12px] text-zinc-300">
      {(["min", "max"] as const).map((key) => <label key={key} className="flex items-center gap-2.5">
        <span className="w-7 shrink-0 text-fg-muted">{key === "min" ? "最小" : "最大"}</span>
        <input className={`${FIELD} flex-1 tabular-nums`} type="number" min={0} step="any"
          aria-invalid={invalid} value={value[key]} onChange={(event) => onChange({ ...value, [key]: event.currentTarget.value })} />
      </label>)}
      <label className="flex items-center gap-2.5"><span className="w-7 shrink-0 text-fg-muted">单位</span>
        <select className={`${FIELD} flex-1`} value={value.unit} onChange={(event) => {
          onChange(changeDurationUnit(value, event.currentTarget.value === "minutes" ? "minutes" : "seconds"));
        }}><option value="seconds">秒</option><option value="minutes">分</option></select>
      </label>
      {invalid && <p className="rounded-ctl bg-amber-400/10 px-2 py-1.5 text-[11px] leading-relaxed text-amber-200" role="status">请输入有效时长，且最小值不能大于最大值。</p>}
    </div>}
  </BrowsePopup>;
}
