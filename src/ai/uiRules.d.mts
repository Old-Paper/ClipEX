// 职责：声明 AI 共享界面规则的 TypeScript 类型。
// 输入：配置回执、异常及模型建议。
// 输出：对应 uiRules.mjs 的纯函数签名。
import type { AiQueueView } from "../types/generated/AiQueueView";

export function summarizeAiQueue(queue: AiQueueView | null): {
  phase: AiQueueView["phase"];
  label: string;
  progress: string | null;
  resumable: boolean;
};

export function aiErrorText(error: unknown, fallback?: string): string;
export function maskedKeyLabel(tail: string | null): string;
export function suggestionChips(values: readonly string[]): string[];
export function isAiScopeCurrent(captured: number, current: number, capturedId: string, currentId: string): boolean;
