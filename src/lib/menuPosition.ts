// 职责：把菜单放在触发点附近的视口范围内。
// 输入：指针坐标、菜单实际尺寸和视口尺寸。
// 输出：在空间不足时翻转并夹取的坐标。
export function menuPosition(anchor: number, size: number, viewport: number) {
  const margin = Math.min(8, viewport / 2);
  const start = anchor + size <= viewport - margin ? anchor : anchor - size;
  return Math.max(margin, Math.min(start, viewport - margin - size));
}
