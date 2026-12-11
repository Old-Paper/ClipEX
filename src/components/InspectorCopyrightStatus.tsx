// 职责：在单选检查器中用图标条编辑音视频版权标识。
// 输入：当前素材 ID、已保存状态及批量保存回调。
// 输出：七个带说明的图标键，再选手动档时恢复自动。
import { automaticCopyrightLabel, COPYRIGHT_LABELS, COPYRIGHT_STATUSES } from "../lib/copyrightStatus";
import type { CopyrightStatus } from "../types/generated/CopyrightStatus";
import { CopyrightStatusIcon } from "./CopyrightStatusIcon";

export function InspectorCopyrightStatus({ id, status, manual, source, saving, onSet }: {
  id: string; status: CopyrightStatus | null; manual: CopyrightStatus | null; source: string | null; saving: boolean;
  onSet: (ids: readonly string[], status: CopyrightStatus | null) => Promise<void>;
}) {
  return <fieldset data-testid="inspector-copyright-status" data-copyright-status={status ?? undefined}
    data-copyright-basis={status ? (manual ? "manual" : "automatic") : undefined} className="min-w-0" aria-busy={saving} disabled={saving}>
    <legend className="mb-1.5 text-[11px] font-medium tracking-wide text-fg-faint">版权标识</legend>
    <div className="flex flex-wrap gap-1">
      {COPYRIGHT_STATUSES.map((value) => {
        const { label: preset, color } = COPYRIGHT_LABELS[value];
        const active = value === status;
        const label = active && !manual ? automaticCopyrightLabel(value, source) : preset;
        return <button key={value} type="button" title={label} aria-label={label} aria-pressed={active}
          data-testid={`inspector-copyright-${value}`} style={active ? { borderColor: color } : undefined}
          className="grid size-6 shrink-0 place-items-center rounded-ctl border border-transparent transition-[scale,background-color,border-color] duration-200 ease-spring hover:bg-white/[0.07] active:scale-90 aria-pressed:bg-white/[0.08] disabled:opacity-50"
          onKeyDown={(event) => { if (event.key === "Enter" || event.key === " ") event.stopPropagation(); }}
          disabled={active && !manual} onClick={() => void onSet([id], value === manual ? null : value)}>
          <CopyrightStatusIcon status={value} />
        </button>;
      })}
    </div>
  </fieldset>;
}
