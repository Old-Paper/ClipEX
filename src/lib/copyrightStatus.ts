// 职责：定义音视频版权标识的前端呈现顺序与文案。
// 输入：Rust 导出的版权状态及素材媒体类型。
// 输出：固定顺序的标识配置与音视频适用判断。
import type { CopyrightStatus } from "../types/generated/CopyrightStatus";
import type { MediaType } from "../types/generated/MediaType";

export const COPYRIGHT_LABELS = {
  copyright_free: { label: "无版权（CC0 / 免证）", color: "#10B981" },
  licensed_with_cert: { label: "有证书（已持授权）", color: "#38BDF8" },
  licensed_missing_cert: { label: "缺证书（待补凭证）", color: "#F59E0B" },
  attribution_required: { label: "需署名（CC-BY）", color: "#A78BFA" },
  non_commercial: { label: "限非商（禁盈利）", color: "#FB923C" },
  copyrighted: { label: "有版权（高风险）", color: "#EF4444" },
  unknown_pending: { label: "待核实（来源不明）", color: "#94A3B8" },
} satisfies Record<CopyrightStatus, { label: string; color: string }>;

export const COPYRIGHT_STATUSES = Object.keys(COPYRIGHT_LABELS) as CopyrightStatus[];

export function automaticCopyrightLabel(status: CopyrightStatus, source: string | null): string {
  const label = {
    copyright_free: "免费许可（按来源条款使用）",
    licensed_with_cert: "有证书（已保存凭证）",
    licensed_missing_cert: "缺证书（建议补存授权）",
    attribution_required: "需署名（见原许可）",
    non_commercial: "限非商（见原许可）",
    copyrighted: COPYRIGHT_LABELS.copyrighted.label,
    unknown_pending: "待核实（许可未确认）",
  }[status];
  return `${label} · 自动${source ? ` · 来源：${source}` : ""}`;
}

export function supportsCopyrightBadge(mediaType: MediaType | null): boolean {
  return mediaType === "audio" || mediaType === "video";
}

export function eligibleCopyrightIds(ids: readonly string[], lookup: (id: string) => MediaType | null | undefined,
  collected: ReadonlySet<string>): string[] {
  return ids.filter((id) => {
    const mediaType = lookup(id);
    // undefined 表示尚未加载；已加载且类型为空时不得使用全选快照。
    return mediaType === undefined ? collected.has(id) : supportsCopyrightBadge(mediaType);
  });
}
