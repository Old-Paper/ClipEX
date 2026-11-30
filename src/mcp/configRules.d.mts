// 职责：声明纯 MCP 界面规则的前端类型。
// 输入：Rust 导出的状态和批次摘要，以及输入草稿和错误。
// 输出：与浏览器和 Node 共用的规则签名。
import type { McpBatchSummary } from "../types/generated/McpBatchSummary";
import type { McpStatus } from "../types/generated/McpStatus";

export function parseMcpPort(draft: string): number | null;
export function mcpTokenLabel(status: Pick<McpStatus, "has_token" | "token_suffix">): string;
export function latestUndoableBatch(batches: readonly McpBatchSummary[]): McpBatchSummary | null;
export function formatMcpClientConfig(raw: string, port: number): string;
export const mcpWriteHelp: string;
export function mcpUndoAdvice(error: unknown): string;
