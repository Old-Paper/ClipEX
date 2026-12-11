// 职责：提供网格、列表及三个卡片信息开关。
// 输入：当前布局和卡片显示偏好。
// 输出：不改变查询参数的视图偏好变更。
import { Grid2X2, List } from "lucide-react";
import type { BrowsePreferences, CardVisibility } from "../lib/browsePreferences";
import { BrowsePopup } from "./BrowsePopup";
import { MENU_HEADING, MENU_ROW, NATIVE_CHECK, NATIVE_RADIO } from "./menuControls";

const fields = [
  ["name", "名称"], ["kind", "类型角标"], ["secondary", "次要信息（时长/大小）"],
] as const satisfies readonly (readonly [keyof CardVisibility, string])[];

export function ViewOptions({ preferences, onChange }: {
  preferences: BrowsePreferences; onChange: (value: BrowsePreferences) => void;
}) {
  const Icon = preferences.layout === "grid" ? Grid2X2 : List;
  return <BrowsePopup name="视图与卡片" caret={false} label={<Icon size={14} aria-hidden="true" />}>
    {() => <>
      <fieldset aria-label="布局" className="grid gap-px p-0.5">
        <legend className={MENU_HEADING}>布局</legend>
        {(["grid", "list"] as const).map((layout) => <label key={layout} className={MENU_ROW}>
          <input type="radio" className={NATIVE_RADIO} checked={preferences.layout === layout}
            onChange={() => onChange({ ...preferences, layout })} />{layout === "grid" ? "网格" : "列表"}
        </label>)}
      </fieldset>
      <div aria-hidden="true" className="mx-1.5 my-1 border-t border-line" />
      <fieldset aria-label="卡片显示" className="grid gap-px p-0.5">
        <legend className={MENU_HEADING}>卡片显示</legend>
        {fields.map(([field, label]) => <label key={field} className={MENU_ROW}>
          <input type="checkbox" checked={preferences.card[field]} className={NATIVE_CHECK}
            onChange={(event) => onChange({ ...preferences, card: { ...preferences.card, [field]: event.target.checked } })} />
          {label}
        </label>)}
      </fieldset>
    </>}
  </BrowsePopup>;
}
