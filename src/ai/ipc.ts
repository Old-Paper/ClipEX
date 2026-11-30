// 职责：封装 AI 配置、素材建议及队列的 Tauri 命令。
// 输入：用户确认后的配置、活动根和素材标识。
// 输出：Rust 导出的只读配置、建议及队列结构；不在浏览器保存凭据。
import { invoke } from "@tauri-apps/api/core";
import type { AiProviderPreset } from "../types/generated/AiProviderPreset";
import type { AiSearchRequest } from "../types/generated/AiSearchRequest";
import type { AiSearchResult } from "../types/generated/AiSearchResult";
import type { AiFacets } from "../types/generated/AiFacets";
import type { AiConfigUpdate } from "../types/generated/AiConfigUpdate";
import type { AiConfigView } from "../types/generated/AiConfigView";
import type { AiConnectionResult } from "../types/generated/AiConnectionResult";
import type { AiQueueView } from "../types/generated/AiQueueView";
import type { AssetAi } from "../types/generated/AssetAi";
import type { AiQueueAction } from "../types/generated/AiQueueAction";

export const getAiConfig = () => invoke<AiConfigView>("ai_get_config");
export const saveAiConfig = (update: AiConfigUpdate) => invoke<AiConfigView>("ai_save_config", { update });
export const clearAiKey = () => invoke<AiConfigView>("ai_clear_key");
export const testAiConnection = () => invoke<AiConnectionResult>("ai_test_connection");
export const getAssetAi = (assetId: string, rootId: string | null) => invoke<AssetAi | null>("ai_get_asset", { assetId, rootId });
export const recognizeAssetAi = (assetId: string, rootId: string | null) => invoke<AiQueueView>("ai_recognize", { assetId, rootId });
export const clearAssetAi = (assetId: string, rootId: string | null) => invoke<void>("ai_clear_asset", { assetId, rootId });
export const getAiQueue = () => invoke<AiQueueView>("ai_queue_status");
export const startAiBatch = (rootId: string) => invoke<AiQueueView>("ai_start_batch", { rootId });
export const controlAiQueue = (action: AiQueueAction) => invoke<AiQueueView>("ai_control_queue", { action });
export const aiOpenPresetConsole = (preset: AiProviderPreset) => invoke<void>("ai_open_preset_console", { preset });
export const aiListFacets = (rootId: string | null) => invoke<AiFacets>("ai_list_facets", { rootId });
export const aiSearchAssets = (request: AiSearchRequest) => invoke<AiSearchResult>("ai_search_assets", { request });
