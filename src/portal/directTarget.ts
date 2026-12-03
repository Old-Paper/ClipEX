// 职责：选择当前库的直下候选目录，不授予写权限。
// 输入：活动库、显式选择的子目录、每库记忆的直下默认目录。
// 输出：待 Rust 确认的单一目标，或无活动库时的 null。
import type { PortalDestination } from "../types/generated/PortalDestination";

export function selectDirectTarget(
  rootId: string | null | undefined,
  selectedRelDir: string | null | undefined,
  defaults: Readonly<Record<string, string>>,
): PortalDestination | null {
  if (!rootId) return null;
  const saved = Object.prototype.hasOwnProperty.call(defaults, rootId) ? defaults[rootId] : undefined;
  return { root_id: rootId, rel_dir: selectedRelDir || saved || "" };
}
