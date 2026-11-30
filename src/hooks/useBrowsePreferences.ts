// 职责：在窗口生命周期内维护并保存素材浏览偏好。
// 输入：浏览器本地存储、排序与布局控件的更新。
// 输出：可响应的偏好，即使浏览器拒绝存储也可以操作。
import { useEffect, useState } from "react";
import { readBrowsePreferences, writeBrowsePreferences } from "../lib/browsePreferences";

function storage() {
  try { return window.localStorage; }
  catch { return undefined; }
}

export function useBrowsePreferences() {
  const [preferences, setPreferences] = useState(() => readBrowsePreferences(storage()));
  useEffect(() => writeBrowsePreferences(storage(), preferences), [preferences]);
  return { preferences, setPreferences };
}
