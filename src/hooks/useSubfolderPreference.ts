// 职责：将子目录显示偏好绑定到 React 状态。
// 输入：一个稳定的持久化键。
// 输出：当前布尔值和支持函数更新的状态 setter。
import { useEffect, useState } from "react";
import { readSubfolderPreference, writeSubfolderPreference } from "../lib/subfolderPreferences";

type Key = Parameters<typeof readSubfolderPreference>[0];
export function useSubfolderPreference(key: Key) {
  const [value, setValue] = useState(() => {
    try { return readSubfolderPreference(key, window.localStorage); }
    catch { return true; }
  });
  useEffect(() => {
    try { writeSubfolderPreference(key, value, window.localStorage); }
    catch { /* Storage may be inaccessible in this WebView. */ }
  }, [key, value]);
  return [value, setValue] as const;
}
