// 职责：提供网格、列表及三个卡片信息开关。
// 输入：当前布局和卡片显示偏好。
// 输出：不改变查询参数的视图偏好变更。
import { Grid2X2, List } from "lucide-react";
import type { BrowsePreferences, CardVisibility } from "../lib/browsePreferences";
import { BrowsePopup } from "./BrowsePopup";

const fields = [
  ["name", "名称"], ["kind", "类型角标"], ["secondary", "次要信息（时长/大小）"],
] as const satisfies readonly (readonly [keyof CardVisibility, string])[];

export function ViewOptions({ preferences, onChange }: {
  preferences: BrowsePreferences; onChange: (value: BrowsePreferences) => void;
}) {
  const Icon = preferences.layout === "grid" ? Grid2X2 : List;
  return <BrowsePopup name="视图与卡片" label={<Icon size={14} aria-hidden="true" />}>
    {() => <>
      <fieldset aria-label="布局" className="grid gap-1 px-1.5 py-1">
        {(["grid", "list"] as const).map((layout) => <label key={layout} className="flex items-center gap-2">
          <input type="radio" className="accent-sky-500" checked={preferences.layout === layout}
            onChange={() => onChange({ ...preferences, layout })} />{layout === "grid" ? "网格" : "列表"}
        </label>)}
      </fieldset>
      <fieldset aria-label="卡片显示" className="grid gap-1 border-t border-white/10 px-1.5 py-1">
        {fields.map(([field, label]) => <label key={field} className="flex items-center gap-2">
          <input type="checkbox" checked={preferences.card[field]} className="accent-sky-500"
            onChange={(event) => onChange({ ...preferences, card: { ...preferences.card, [field]: event.target.checked } })} />
          {label}
        </label>)}
      </fieldset>
    </>}
  </BrowsePopup>;
}
