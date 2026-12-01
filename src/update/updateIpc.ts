// 职责：封装主窗口的更新设置、检查及浏览器打开命令。
// 输入：Tauri invoke、用户更新偏好与后端确认的发行版本。
// 输出：使用 ts-rs 生成契约的类型化更新结果。
import { invoke } from "@tauri-apps/api/core";
import type { UpdateSettingsView } from "../types/generated/UpdateSettingsView";
import type { UpdateCheckResult } from "../types/generated/UpdateCheckResult";

export const updateIpc = {
  settings: () => invoke<UpdateSettingsView>("get_update_settings"),
  preferences: (autoCheckUpdates: boolean, includePrereleaseUpdates: boolean) =>
    invoke<UpdateSettingsView>("set_update_preferences", { autoCheckUpdates, includePrereleaseUpdates }),
  ignore: (version: string) => invoke<UpdateSettingsView>("ignore_update_version", { version }),
  clear: () => invoke<UpdateSettingsView>("clear_ignored_update_version"),
  check: (manual: boolean) => invoke<UpdateCheckResult>("check_for_updates", { manual }),
  open: (url: string) => invoke<void>("open_update_release_url", { url }),
};
