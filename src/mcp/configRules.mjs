// 职责：封装可独立验证的 MCP 设置、展示和撤销规则。
// 输入：端口草稿、脱敏状态、按新到旧排列的批次和撤销错误。
// 输出：合法端口、遮盖后的尾号、当前可撤销批次和操作建议。
export function parseMcpPort(draft) {
  if (!/^[0-9]{1,5}$/.test(draft)) return null;
  const port = Number(draft);
  return port >= 1024 && port <= 65535 ? port : null;
}

export function mcpTokenLabel(status) {
  const { has_token: hasToken, token_suffix: suffix } = status;
  if (!hasToken) return "未生成";
  return typeof suffix === "string" && /^[A-Za-z0-9_-]{4}$/.test(suffix) ? `••••${suffix}` : "已生成";
}

export function latestUndoableBatch(batches) {
  return batches.find((batch) => !batch.undone) ?? null;
}

export function formatMcpClientConfig(raw, port) {
  const client = JSON.parse(raw).mcpServers?.clipex;
  const expected = `http://127.0.0.1:${port}/mcp`;
  if (!Number.isInteger(port) || port < 1024 || port > 65535 || client?.type !== "http"
      || client.url !== expected || !/^Bearer [A-Za-z0-9_-]{43}$/.test(client.headers?.Authorization ?? "")) {
    throw new Error("MCP 客户端配置无效。");
  }
  return JSON.stringify({ mcpServers: { clipex: { type: "http", url: expected,
    headers: { Authorization: client.headers.Authorization } } } }, null, 2);
}

export const mcpWriteHelp = "允许外部 AI 合并标签、移动与重命名；永不删除文件或修改版权证书。请只连接受信任的客户端。";

export function mcpUndoAdvice(error) {
  const code = error && typeof error === "object" ? error.code : null;
  switch (code) {
    case "mcp_batch_unavailable": return "请查看最近批次并选择仍可撤销的记录。";
    case "mcp_recovery_conflict": return "请先核对上次整理的文件位置和元数据，再重试。";
    case "folder_busy":
    case "scan_busy":
    case "guard_paused": return "请等待当前任务结束或守护恢复后重试。";
    default: return "请检查素材库是否在线，以及文件位置、目标占用或标签是否在整理后改动；解决冲突后重试。";
  }
}
