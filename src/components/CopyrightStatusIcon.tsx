// 职责：以统一的 Lucide 图形与颜色呈现版权标识。
// 输入：已保存的版权状态和展示尺寸。
// 输出：可用于封面、检查器与选择菜单的 SVG。
import { AtSign, CheckCircle2, Copyright, FileCheck2, FileWarning, HelpCircle, ShieldAlert } from "lucide-react";
import { automaticCopyrightLabel, COPYRIGHT_LABELS } from "../lib/copyrightStatus";
import type { CopyrightStatus } from "../types/generated/CopyrightStatus";

const ICONS = {
  copyright_free: CheckCircle2,
  licensed_with_cert: FileCheck2,
  licensed_missing_cert: FileWarning,
  attribution_required: AtSign,
  non_commercial: ShieldAlert,
  copyrighted: Copyright,
  unknown_pending: HelpCircle,
} satisfies Record<CopyrightStatus, typeof CheckCircle2>;

export function CopyrightStatusIcon({ status, size = 14 }: { status: CopyrightStatus; size?: number }) {
  const Icon = ICONS[status];
  return <Icon size={size} style={{ color: COPYRIGHT_LABELS[status].color }} aria-hidden="true" />;
}

export function AssetCopyrightBadge({ status, manual, source }: {
  status: CopyrightStatus; manual: CopyrightStatus | null; source: string | null;
}) {
  const { color } = COPYRIGHT_LABELS[status];
  const label = manual ? COPYRIGHT_LABELS[status].label : automaticCopyrightLabel(status, source);
  return <span data-testid="asset-copyright-badge" data-copyright-status={status} data-copyright-basis={manual ? "manual" : "automatic"}
    role="img" title={label} aria-label={label}
    className="grid size-4 shrink-0 place-items-center rounded-[4px] border bg-black/60" style={{ borderColor: `${color}80` }}>
    <CopyrightStatusIcon status={status} size={11} />
  </span>;
}
