// 职责：声明 AI 预设界面默认值及凭据隔离判断的类型。
// 输入：Rust 导出的 AI 配置及预设契约。
// 输出：纯 JavaScript 预设规则的 TypeScript 类型。
import type { AiConfigView } from "../types/generated/AiConfigView";
import type { AiProviderPreset } from "../types/generated/AiProviderPreset";

type Identity = Pick<AiConfigView, "preset" | "provider_kind" | "base_url">;
type Defaults = Pick<AiConfigView, "provider_kind" | "base_url" | "model_id" | "audio_enabled" | "disable_thinking" | "batch_interval_ms">;

export const AI_PRESET_ORDER: readonly AiProviderPreset[];
export const AI_LOCAL_ENDPOINT_EXAMPLE: string;
export const AI_LOCAL_MODEL_EXAMPLE: string;
export const AI_COMPATIBLE_MODEL_EXAMPLE: string;
export const AI_PRESETS: Readonly<Record<AiProviderPreset, Defaults & { label: string; guide: string }>>;
export function aiPresetDefaults(preset: AiProviderPreset): Defaults & { preset: AiProviderPreset };
export function aiConfigIdentityChanged(saved: Identity, draft: Identity): boolean;
