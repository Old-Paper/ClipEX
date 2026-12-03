// 职责：统一素材与同步界面的文件体积显示。
// 输入：十进制字节字符串或非负整数字节数。
// 输出：以 1024 进位的 B / KB / MB / GB；缺失或无效时返回空字符串。
const UNITS = ["B", "KB", "MB", "GB"];

export function formatFileSize(value: string | number | null | undefined): string {
  if (value == null || (typeof value === "string" && !/^\d+$/.test(value))) return "";
  let amount = Number(value);
  if (!Number.isInteger(amount) || amount < 0) return "";

  let unit = 0;
  while (amount >= 1024 && unit < UNITS.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return `${Number(amount.toFixed(2))} ${UNITS[unit]}`;
}
