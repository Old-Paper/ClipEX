// 职责：提供子目录浏览偏好的持久化键和值解析。
// 输入：可选存储接口及布尔偏好。
// 输出：读不到值时默认开启，存储故障不阻断浏览。
export const INCLUDE_SUBFOLDERS_KEY = "clipex.include-subfolders";
export const SUBFOLDERS_EXPANDED_KEY = "clipex.subfolders-expanded";

type PreferenceKey = typeof INCLUDE_SUBFOLDERS_KEY | typeof SUBFOLDERS_EXPANDED_KEY;
export function readSubfolderPreference(key: PreferenceKey, storage: Pick<Storage, "getItem">): boolean {
  try { return storage.getItem(key) !== "false"; }
  catch { return true; }
}

export function writeSubfolderPreference(key: PreferenceKey, value: boolean, storage: Pick<Storage, "setItem">): void {
  try { storage.setItem(key, String(value)); }
  catch { /* A blocked setting should not interrupt the current view. */ }
}
