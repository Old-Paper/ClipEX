// 职责：对接后台媒体作业状态与视口优先级 IPC。
// 输入：Tauri invoke、当前窗格视口和悬停事件。
// 输出：生成类型的后台快照及合并后的非阻塞优先级请求。
import { invoke } from "@tauri-apps/api/core";
import { createMediaPriority } from "../lib/mediaPriority";
import type { MediaEnrichmentStatus } from "../types/generated/MediaEnrichmentStatus";

export function mediaEnrichmentStatus(): Promise<MediaEnrichmentStatus> {
  return invoke("media_enrichment_status");
}

export const mediaPriority = createMediaPriority((visibleIds, hoveredId) => {
  void invoke("prioritize_media_enrichment", { visibleIds, hoveredId }).catch(() => {
    // Priority is a hint: a failed IPC must not affect browsing or native dragging.
  });
});
