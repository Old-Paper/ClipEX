// 职责：定义前端候选版本、手动反馈和启动检查的状态规则。
// 输入：后端生成的更新契约、最新设置与一次性启动定时器。
// 输出：不进行网络访问的可测规则；自动失败不会变成用户消息。
import type { UpdateCheckResult } from "../types/generated/UpdateCheckResult";
import type { UpdateRelease } from "../types/generated/UpdateRelease";
import type { UpdateSettingsView } from "../types/generated/UpdateSettingsView";

export const STARTUP_UPDATE_DELAY_MS = 6000;
export const CHECK_FAILED = "无法检查更新。请检查网络连接，稍后重试。";
export const CHECK_SKIPPED = "暂时无法检查更新，请稍后重试。";

export type ManualUpdateResult =
  | { kind: "error"; message: string }
  | { kind: "up_to_date" }
  | { kind: "available"; release: UpdateRelease };

export function canAutoCheck(settings: UpdateSettingsView | null): boolean {
  return !!settings?.checks_available && settings.auto_check_updates;
}

export function scheduleStartupCheck<T>(
  check: () => void,
  setTimer: (callback: () => void, delay: number) => T,
  clearTimer: (handle: T) => void,
): () => void {
  const handle = setTimer(check, STARTUP_UPDATE_DELAY_MS);
  return () => clearTimer(handle);
}

export function selectBadge(settings: UpdateSettingsView | null, release: UpdateRelease | null): UpdateRelease | null {
  if (!settings?.checks_available || !release || (release.prerelease && !settings.include_prerelease_updates)) return null;
  return settings.ignored_update_version === release.version ? null : release;
}

export function manualOutcome(result: UpdateCheckResult): ManualUpdateResult {
  switch (result.status) {
    case "available": return { kind: "available", release: result.release };
    case "up_to_date": return { kind: "up_to_date" };
    case "failed": return { kind: "error", message: result.message || CHECK_FAILED };
    case "skipped": return { kind: "error", message: CHECK_SKIPPED };
  }
}

export function withLatestCheckTime(settings: UpdateSettingsView, latest: UpdateSettingsView | null): UpdateSettingsView {
  const ts = latest?.last_update_check_ts ?? null;
  if (ts === null || (settings.last_update_check_ts !== null && settings.last_update_check_ts >= ts)) return settings;
  return { ...settings, last_update_check_ts: ts };
}
