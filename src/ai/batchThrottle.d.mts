// 职责：为批量识别设置页规则提供类型。
// 输入：秒数编辑文本。
// 输出：可提交的毫秒数。
export const AI_DEFAULT_BATCH_INTERVAL_MS: number;
export const AI_BATCH_MIN_SECONDS: number;
export const AI_BATCH_MAX_SECONDS: number;
export function aiBatchIntervalFromSeconds(value: string): number;
