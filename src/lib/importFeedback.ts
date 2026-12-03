// 职责：将系统文件导入回执转成安静刷新决策和用户摘要。
// 输入：Rust 导入结果，或取消文件选择时的 null。
// 输出：需要刷新哪些范围、计数与第一条警告；取消不执行后续动作。
import type { ImportDropResult } from "../types/generated/ImportDropResult";

export function consumeImportReceipt(result: ImportDropResult | null, actions: {
  refreshRoots: () => void;
  refreshIndexed: () => void;
  notify: (message: string, tone: "error" | "info") => void;
}) {
  if (!result) return;
  if (result.mounted) actions.refreshRoots();
  if (result.mounted || result.copied || result.in_place) actions.refreshIndexed();
  const summary = [
    result.copied && `已导入 ${result.copied} 个文件`,
    result.in_place && `${result.in_place} 个文件已在目标目录，已刷新索引`,
    result.mounted && `已挂载 ${result.mounted} 个目录`,
    result.skipped && `已跳过 ${result.skipped} 项`,
    result.locked_sources && `${result.locked_sources} 个源文件被占用，未入库；解除占用后请重新拖入或选择`,
  ].filter(Boolean).join("，") || "没有新增素材";
  const detail = result.warnings[0];
  actions.notify(detail ? `${summary}；${detail}${result.warnings.length > 1 ? `（共 ${result.warnings.length} 条提示）` : ""}` : summary,
    detail || result.locked_sources ? "error" : "info");
}
