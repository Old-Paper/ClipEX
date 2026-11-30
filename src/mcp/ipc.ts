// 职责：隔离 ClipEX 主窗口的 MCP 命令、事件与显式复制操作。
// 输入：Rust 导出的状态、监听设置、批次标识和用户复制手势。
// 输出：有类型的 IPC；客户端配置只传给剪贴板，不进入 React 状态。
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { McpBatchSummary } from "../types/generated/McpBatchSummary";
import type { McpClientConfig } from "../types/generated/McpClientConfig";
import type { McpConfig } from "../types/generated/McpConfig";
import type { McpStatus } from "../types/generated/McpStatus";
import { formatMcpClientConfig } from "./configRules.mjs";

export const mcp = {
  status: () => invoke<McpStatus>("mcp_get_status"),
  save: (config: McpConfig) => invoke<McpStatus>("mcp_save_config", { config }),
  rotate: () => invoke<McpStatus>("mcp_rotate_token"),
  async copyClientConfig(port: number) {
    const { client_config } = await invoke<McpClientConfig>("mcp_copy_client_config");
    await navigator.clipboard.writeText(formatMcpClientConfig(client_config, port));
  },
  listBatches: () => invoke<McpBatchSummary[]>("mcp_list_batches"),
  undo: (batchId: string) => invoke<McpBatchSummary>("mcp_undo_batch", { batchId }),
  listen: (onBatch: (batch: McpBatchSummary) => void) =>
    getCurrentWebviewWindow().listen<McpBatchSummary>("mcp-batch-changed", ({ payload }) => onBatch(payload)),
};
