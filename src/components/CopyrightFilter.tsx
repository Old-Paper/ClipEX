// 职责：显示独立的音视频版权标识筛选。
// 输入：当前筛选选择及更新回调；null 表示未标注。
// 输出：有计数、保留多选弹层的筛选控件。
import { toggleChoice } from "../lib/browseFilters";
import { COPYRIGHT_LABELS, COPYRIGHT_STATUSES } from "../lib/copyrightStatus";
import type { CopyrightStatus } from "../types/generated/CopyrightStatus";
import { BrowsePopup } from "./BrowsePopup";
import { CopyrightStatusIcon } from "./CopyrightStatusIcon";
import { COUNT_BADGE, MENU_ROW, NATIVE_CHECK } from "./menuControls";

export function CopyrightFilter({ value, onChange }: {
  value: readonly (CopyrightStatus | null)[]; onChange: (value: (CopyrightStatus | null)[]) => void;
}) {
  return <BrowsePopup name="版权标识" testId="copyright-filter" label={<>版权标识{value.length > 0 &&
    <span className={`${COUNT_BADGE} animate-pop-in`}>{value.length}</span>}</>}>
    {() => [...COPYRIGHT_STATUSES, null].map((status) => {
      const token = status ?? "unmarked";
      return <label key={token} className={MENU_ROW}>
        <input data-testid={`copyright-filter-${token}`} className={NATIVE_CHECK} type="checkbox" checked={value.includes(status)}
          onChange={(event) => onChange(toggleChoice(value, status, event.currentTarget.checked))} />
        {status ? <><CopyrightStatusIcon status={status} />{status === "copyright_free" ? "无版权 / 免费许可" : COPYRIGHT_LABELS[status].label}</> : "未标注"}
      </label>;
    })}
  </BrowsePopup>;
}
