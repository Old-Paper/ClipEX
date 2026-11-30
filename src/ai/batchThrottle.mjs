// 职责：定义批量识别开关的默认间隔与设置页输入校验。
// 输入：表单的秒数字符串或当前保存的毫秒间隔。
// 输出：可提交的毫秒值，非法内容返回 NaN。
export const AI_DEFAULT_BATCH_INTERVAL_MS = 4200;
export const AI_BATCH_MIN_SECONDS = 1;
export const AI_BATCH_MAX_SECONDS = 30;

export function aiBatchIntervalFromSeconds(value) {
  const seconds = Number(value);
  return seconds >= AI_BATCH_MIN_SECONDS && seconds <= AI_BATCH_MAX_SECONDS
    ? Math.round(seconds * 1000)
    : NaN;
}
