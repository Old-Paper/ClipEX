// 职责：封装引导专用的主窗口 IPC。
// 输入：目录路径、可选名称以及待保存的引导偏好。
// 输出：启动许可、可选依赖状态与后端确认的绝对路径。
import { invoke } from "@tauri-apps/api/core";
import type { OnboardingEnvironment } from "../types/generated/OnboardingEnvironment";
import type { OnboardingPreferences } from "../types/generated/OnboardingPreferences";
import type { OnboardingStatus } from "../types/generated/OnboardingStatus";

export function onboardingStatus(): Promise<OnboardingStatus> {
  return invoke("onboarding_status");
}

export function probeOnboardingEnvironment(): Promise<OnboardingEnvironment> {
  return invoke("probe_onboarding_environment");
}

export function validateOnboardingDirectory(path: string, name: string | null): Promise<string> {
  return invoke("validate_onboarding_directory", { path, name });
}

export function createOnboardingDirectory(parent: string, name: string): Promise<string> {
  return invoke("create_onboarding_directory", { parent, name });
}

export function completeOnboarding(preferences: OnboardingPreferences | null): Promise<void> {
  return invoke("complete_onboarding", { preferences });
}
