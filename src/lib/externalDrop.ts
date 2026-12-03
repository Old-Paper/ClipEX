// 职责：识别没有本机文件的外部拖放，不读取外部文本或虚拟附件。
// 输入：DOM 拖放类型、文件数量和内部拖动标记。
// 输出：是否应显示替代操作；不会从 URI 或文本生成导入路径。
export const NONLOCAL_DROP = "未收到本机文件。请先保存网页或聊天附件，再拖入或选择文件。";

export function isNonlocalDrop(types: readonly string[], fileCount: number, internal: boolean, dropped: boolean) {
  if (internal || fileCount > 0) return false;
  // During dragover browsers hide file contents, even for real Explorer files.
  if (types.includes("Files")) return dropped;
  return types.some((type) => ["text/plain", "text/uri-list", "text/html", "DownloadURL"].includes(type));
}
