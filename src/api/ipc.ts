// 职责：封装 Rust IPC 调用，返回 ts-rs 生成的类型。
// 输入：@tauri-apps/api 的 invoke 与已在 capability 中放行的命令名。
// 输出：类型化的 Promise；Rust 拒绝值使用 IpcError，不手写 DTO。
import { invoke } from "@tauri-apps/api/core";
import type { AppSettings } from "../types/generated/AppSettings";
import type { GuardStatus } from "../types/generated/GuardStatus";
import type { AssetCardPage } from "../types/generated/AssetCardPage";
import type { AssetCardQuery } from "../types/generated/AssetCardQuery";
import type { AssetDetail } from "../types/generated/AssetDetail";
import type { AssetMediaSpecs } from "../types/generated/AssetMediaSpecs";
import type { AssetRightsView } from "../types/generated/AssetRightsView";
import type { SaveAssetRightsRequest } from "../types/generated/SaveAssetRightsRequest";
import type { SetAssetCopyrightStatusesRequest } from "../types/generated/SetAssetCopyrightStatusesRequest";
import type { NoteWriteResult } from "../types/generated/NoteWriteResult";
import type { TagSummary } from "../types/generated/TagSummary";
import type { AssetPathInfo } from "../types/generated/AssetPathInfo";
import type { DragOutcome } from "../types/generated/DragOutcome";
import type { FolderMutationResult } from "../types/generated/FolderMutationResult";
import type { FolderNode } from "../types/generated/FolderNode";
import type { TrashEntry } from "../types/generated/TrashEntry";
import type { TrashMutationResult } from "../types/generated/TrashMutationResult";
import type { HealthStatus } from "../types/generated/HealthStatus";
import type { ImportDropResult } from "../types/generated/ImportDropResult";
import type { IpcError } from "../types/generated/IpcError";
import type { RootInfo } from "../types/generated/RootInfo";
import type { RuntimePaths } from "../types/generated/RuntimePaths";
import type { ScanSummary } from "../types/generated/ScanSummary";
import type { StillPreview } from "../types/generated/StillPreview";
import type { SyncAction } from "../types/generated/SyncAction";
import type { SyncConfigUpdate } from "../types/generated/SyncConfigUpdate";
import type { SyncConfigView } from "../types/generated/SyncConfigView";
import type { SyncConflictInfo } from "../types/generated/SyncConflictInfo";
import type { SyncStatus } from "../types/generated/SyncStatus";
import type { BisyncHealth } from "../types/generated/BisyncHealth";
import type { BisyncPreparation } from "../types/generated/BisyncPreparation";
import type { SyncMediaConflict } from "../types/generated/SyncMediaConflict";
import type { SyncMediaConflictResolution } from "../types/generated/SyncMediaConflictResolution";

import type { VideoPreviewRequest } from "../types/generated/VideoPreviewRequest";
import type { VideoPreviewSession } from "../types/generated/VideoPreviewSession";

export function beginVideoPreview(request: VideoPreviewRequest): Promise<VideoPreviewSession> {
  return invoke("begin_video_preview", { request });
}

export function cancelVideoPreview(epoch: number): Promise<void> {
  return invoke("cancel_video_preview", { epoch });
}

export type { IpcError } from "../types/generated/IpcError";

export function healthCheck(): Promise<HealthStatus> {
  return invoke<HealthStatus>("health_check");
}

export function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>("get_settings");
}

export function updateSettings(settings: AppSettings): Promise<AppSettings> {
  return invoke<AppSettings>("update_settings", { settings });
}

export function getGuardStatus(): Promise<GuardStatus> {
  return invoke<GuardStatus>("get_guard_status");
}

export function getSyncConfig(): Promise<SyncConfigView> {
  return invoke<SyncConfigView>("get_sync_config");
}

export function updateSyncConfig(config: SyncConfigUpdate): Promise<SyncConfigView> {
  return invoke<SyncConfigView>("update_sync_config", { config });
}

export function getSyncStatus(): Promise<SyncStatus> {
  return invoke<SyncStatus>("get_sync_status");
}

export function startGoogleOAuth(): Promise<void> {
  return invoke<void>("start_google_oauth");
}

export function cancelGoogleOAuth(): Promise<void> {
  return invoke<void>("cancel_google_oauth");
}

export function disconnectGoogleAccount(): Promise<void> {
  return invoke<void>("disconnect_google_account");
}

export function triggerSync(action: SyncAction): Promise<void> {
  return invoke<void>("trigger_sync", { action });
}

export function cancelSync(): Promise<void> {
  return invoke<void>("cancel_sync");
}

export function getBisyncHealth(): Promise<BisyncHealth> {
  return invoke("get_bisync_health");
}

export function prepareBisync(action: BisyncPreparation, confirmation: string): Promise<void> {
  return invoke("prepare_bisync", { action, confirmation });
}

export function listSyncConflicts(): Promise<SyncConflictInfo[]> {
  return invoke<SyncConflictInfo[]>("list_sync_conflicts");
}

export function listSyncMediaConflicts(): Promise<SyncMediaConflict[]> {
  return invoke("list_sync_media_conflicts");
}

export function resolveSyncMediaConflict(resolution: SyncMediaConflictResolution): Promise<void> {
  return invoke("resolve_sync_media_conflict", { resolution });
}

export function addRoot(path: string): Promise<RootInfo> {
  return invoke<RootInfo>("add_root", { path });
}

export function importDroppedPaths(paths: string[], targetDir: string | null): Promise<ImportDropResult> {
  return invoke<ImportDropResult>("import_dropped_paths", { paths, targetDir });
}

export function importPickedFiles(targetDir: string): Promise<ImportDropResult | null> {
  return invoke<ImportDropResult | null>("import_picked_files", { targetDir });
}

export function listRoots(): Promise<RootInfo[]> {
  return invoke<RootInfo[]>("list_roots");
}

export function removeRoot(rootId: string): Promise<void> {
  return invoke("remove_root", { rootId });
}

export function listFolders(rootId: string | null = null): Promise<FolderNode[]> {
  return invoke<FolderNode[]>("list_folders", { rootId });
}

export function createFolder(rootId: string, parentRelPath: string, name: string): Promise<FolderMutationResult> {
  return invoke("create_folder", { rootId, parentRelPath, name });
}

export function renameFolder(rootId: string, relPath: string, name: string): Promise<FolderMutationResult> {
  return invoke("rename_folder", { rootId, relPath, name });
}

export function moveFolder(rootId: string, relPath: string, targetParentRelPath: string): Promise<FolderMutationResult> {
  return invoke("move_folder", { rootId, relPath, targetParentRelPath });
}

export function reorderFolder(rootId: string, relPath: string, targetRelPath: string, after: boolean): Promise<void> {
  return invoke("reorder_folder", { rootId, relPath, targetRelPath, after });
}

export function revealFolder(rootId: string, relPath: string): Promise<void> {
  return invoke("reveal_folder", { rootId, relPath });
}

export function trashFolder(rootId: string, relPath: string): Promise<TrashMutationResult> {
  return invoke("trash_folder", { rootId, relPath });
}

export function trashAssets(assetIds: readonly string[]): Promise<TrashMutationResult> {
  return invoke("trash_assets", { assetIds });
}

export function listTrash(): Promise<TrashEntry[]> {
  return invoke("list_trash");
}

export function restoreTrash(rootId: string, trashId: string): Promise<FolderMutationResult> {
  return invoke("restore_trash", { rootId, trashId });
}

export function deleteTrash(rootId: string, trashId: string, confirmed: boolean): Promise<TrashMutationResult> {
  return invoke("delete_trash", { rootId, trashId, confirmed });
}

export function clearTrash(confirmed: boolean): Promise<TrashMutationResult> {
  return invoke("clear_trash", { confirmed });
}

export function scanRoot(rootId: string, forceRehash = false): Promise<ScanSummary> {
  return invoke<ScanSummary>("scan_root", { rootId, forceRehash });
}

export function listAssetCards(query: AssetCardQuery): Promise<AssetCardPage> {
  return invoke<AssetCardPage>("list_asset_cards", { query });
}

export function prepareStillPreview(assetId: string): Promise<StillPreview> {
  return invoke<StillPreview>("prepare_still_preview", { assetId });
}

export function getPreviewPath(assetId: string): Promise<string | null> {
  return invoke<string | null>("get_preview_path", { assetId });
}

export function resolveAssetPath(assetId: string): Promise<AssetPathInfo> {
  return invoke<AssetPathInfo>("resolve_asset_path", { assetId });
}

export function runtimePaths(): Promise<RuntimePaths> {
  return invoke<RuntimePaths>("runtime_paths");
}

/** Native folder picker run by Rust; resolves to null when the user cancels. */
export function pickRootFolder(): Promise<string | null> {
  return invoke<string | null>("pick_root_folder");
}

export function openAssetExternal(assetId: string): Promise<void> {
  return invoke<void>("open_asset_external", { assetId });
}

/**
 * Native OLE drag-out (CF_HDROP, DROPEFFECT_COPY only). Must be invoked while the primary
 * button is still held; resolves after the user drops or cancels.
 */
export function startAssetDrag(assetIds: string[]): Promise<DragOutcome> {
  return invoke<DragOutcome>("start_asset_drag", { assetIds });
}

export function getAssetDetail(assetId: string): Promise<AssetDetail> {
  return invoke<AssetDetail>("get_asset_detail", { assetId });
}

export function getAssetMediaSpecs(assetId: string): Promise<AssetMediaSpecs> {
  return invoke("get_asset_media_specs", { assetId });
}

export function getAssetRights(assetId: string): Promise<AssetRightsView> {
  return invoke("get_asset_rights", { assetId });
}

export function saveAssetRights(request: SaveAssetRightsRequest): Promise<AssetRightsView> {
  return invoke("save_asset_rights", { request });
}

export function setAssetCopyrightStatuses(request: SetAssetCopyrightStatusesRequest): Promise<void> {
  return invoke("set_asset_copyright_statuses", { request });
}

export function openAssetSourceUrl(assetId: string): Promise<void> {
  return invoke("open_asset_source_url", { assetId });
}

export function revealAsset(assetId: string): Promise<void> {
  return invoke("reveal_asset", { assetId });
}

export function upsertNote(assetId: string, body: string, expectedUpdatedAt: number | null): Promise<NoteWriteResult> {
  return invoke<NoteWriteResult>("upsert_note", { assetId, body, expectedUpdatedAt });
}

export function listTags(rootId: string | null = null): Promise<TagSummary[]> {
  return invoke<TagSummary[]>("list_tags", { rootId });
}

export function backfillMissingColors(limit: number | null = null): Promise<number> {
  return invoke<number>("backfill_missing_colors", { limit });
}

export function isAssetNotFound(error: unknown): boolean {
  return typeof error === "object" && error !== null && "code" in error && error.code === "asset_not_found";
}

/** Narrow an unknown rejection to a readable message (IpcError or anything else). */
export function errorText(error: unknown): string {
  if (typeof error === "object" && error !== null && "code" in error && "message" in error) {
    const e = error as IpcError;
    return `${e.message} (${e.code})`;
  }
  return String(error);
}
