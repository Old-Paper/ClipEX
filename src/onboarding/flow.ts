// 职责：定义新手引导的触发条件与可重试的完成顺序。
// 输入：启动门槛、本次向导状态和可注入的目录／挂载／设置操作。
// 输出：向导开关与已挂载的根 ID，不依赖窗口或 Tauri。
import type { OnboardingPreferences } from "../types/generated/OnboardingPreferences";

export type OnboardingChoice = "existing" | "new" | "rclone";
export type LocalDirectory = { path: string; name: string | null };
export type Opening = "pending" | "open" | "settled";

export function automaticOpening({ supported, allowed, completed, rootCount }: {
  supported: boolean;
  allowed: boolean | null;
  completed: boolean | null;
  rootCount: number | null;
}): Opening {
  if (!supported || allowed === false) return "settled";
  if (allowed === null || completed === null || rootCount === null) return "pending";
  return !completed && rootCount === 0 ? "open" : "settled";
}

export function nextOpening(current: Opening, event: Opening | "manual" | "dismiss"): Opening {
  if (event === "manual") return "open";
  if (event === "dismiss") return "settled";
  return current === "pending" ? event : current;
}

export function previewDirectory(parent: string, name: string): string {
  if (!parent.trim() || !name) return "";
  return `${parent.trim().replace(/[\\/]+$/, "")}\\${name}`;
}

export function directoryName(path: string): string {
  const segments = path.replace(/[\\/]+$/, "").split(/[\\/]/);
  return segments[segments.length - 1] || path;
}

export async function finishLibrary(directory: LocalDirectory, preferences: OnboardingPreferences,
  progress: { createdPath: string | null }, operations: {
    create: (parent: string, name: string) => Promise<string>;
    mount: (path: string) => Promise<string>;
    complete: (preferences: OnboardingPreferences) => Promise<void>;
  }): Promise<string> {
  let path = directory.path;
  if (directory.name !== null) {
    // A successful create survives later failures; never treat a pre-existing directory as this output.
    progress.createdPath ??= await operations.create(directory.path, directory.name);
    path = progress.createdPath;
  }
  // add_root is idempotent on the canonical path, including after a failed refresh or settings save.
  const rootId = await operations.mount(path);
  await operations.complete(preferences);
  return rootId;
}
