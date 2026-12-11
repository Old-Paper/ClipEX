// 职责：提供剪辑筛选的类型、版权、评分、日期和快捷开关。
// 输入：当前筛选草稿及更新函数。
// 输出：无 IPC 的中文筛选控件与数量提示。
import type { Library } from "../hooks/useLibrary";
import { toggleChoice } from "../lib/browseFilters";
import type { CardRightsFilter } from "../types/generated/CardRightsFilter";
import type { CardMediaKind } from "../types/generated/CardMediaKind";
import type { ImportedWithin } from "../types/generated/ImportedWithin";
import { BrowsePopup, POPUP_BUTTON } from "./BrowsePopup";
import { CopyrightFilter } from "./CopyrightFilter";
import { FilterDuration } from "./FilterDuration";
import { COUNT_BADGE, MENU_ROW, NATIVE_CHECK, NATIVE_RADIO } from "./menuControls";

const KINDS = { video: "视频", audio: "音频", image: "图片" } satisfies Record<CardMediaKind, string>;
const RIGHTS = {
  pixabay_certified: "已认证", free_commercial: "免费可商用", attribution_commercial: "署名可商用",
  non_commercial: "仅非商用", unverified: "未核验", paid_commercial: "付费授权",
  missing_certificate: "缺证书", unfilled: "未填写",
} satisfies Record<CardRightsFilter, string>;
const RATINGS = [[1, "1 星"], [2, "2 星"], [3, "3 星"], [4, "4 星"], [5, "5 星"], [0, "尚未评分"]] as const;
const DATES = { today: "今日", last7d: "最近 7 日", last30d: "最近 30 日" } satisfies Record<ImportedWithin, string>;

function entries<K extends string>(labels: Record<K, string>): [K, string][] {
  return Object.entries(labels) as [K, string][];
}

function Multiple<T extends string | number>({ label, options, value, onChange }: {
  label: string; options: readonly (readonly [T, string])[]; value: readonly T[]; onChange: (value: T[]) => void;
}) {
  return <BrowsePopup name={label} label={<>{label}{value.length > 0 && <Badge count={value.length} />}</>}>
    {() => options.map(([key, text]) => <label className={MENU_ROW} key={key}>
      <input className={NATIVE_CHECK} type="checkbox" checked={value.includes(key)}
        onChange={(event) => onChange(toggleChoice(value, key, event.currentTarget.checked))} />{text}
    </label>)}
  </BrowsePopup>;
}

function Badge({ count }: { count: number }) {
  return <span className={`${COUNT_BADGE} animate-pop-in`}>{count}</span>;
}

export function ClipFilters({ lib }: { lib: Library }) {
  const { browse, updateBrowse, browseFilterCount } = lib;
  return <div role="group" aria-label="剪辑筛选" className="flex flex-wrap items-center gap-1">
    <Multiple label="类型" options={entries<CardMediaKind>(KINDS)} value={browse.kinds} onChange={(value) => updateBrowse("kinds", value)} />
    <Multiple label="版权状态" options={entries<CardRightsFilter>(RIGHTS)} value={browse.rights} onChange={(value) => updateBrowse("rights", value)} />
    <CopyrightFilter value={browse.copyright} onChange={(value) => updateBrowse("copyright", value)} />
    <Multiple label="评分" options={RATINGS} value={browse.ratings} onChange={(value) => updateBrowse("ratings", value)} />
    <FilterDuration value={browse.duration} onChange={(value) => updateBrowse("duration", value)} />
    <BrowsePopup name="导入时间" label={<>导入时间{browse.imported && <Badge count={1} />}</>}>
      {(close) => <fieldset className="grid gap-px p-0.5">
        {([[null, "不限"], ...entries<ImportedWithin>(DATES)] as const).map(([key, label]) => <label key={label} className={MENU_ROW}>
          <input type="radio" className={NATIVE_RADIO} checked={browse.imported === key}
            onChange={() => { updateBrowse("imported", key); close(); }} />{label}
        </label>)}
      </fieldset>}
    </BrowsePopup>
    <span aria-hidden="true" className="mx-1 h-4 w-px bg-line-strong" />
    {([["untagged", "无标签"], ["hasNote", "有备注"]] as const).map(([key, label]) =>
      <button key={key} type="button" className={`${POPUP_BUTTON} aria-pressed:bg-accent-soft aria-pressed:text-sky-100`}
        aria-pressed={browse[key]} onClick={() => updateBrowse(key, !browse[key])}>{label}</button>)}
    {browseFilterCount > 0 && <span aria-label={`已激活 ${browseFilterCount} 项筛选`}><Badge count={browseFilterCount} /></span>}
  </div>;
}
