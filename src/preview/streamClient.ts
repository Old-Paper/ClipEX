// 职责：持有当前视频请求世代，并在换源时撤销后端准备或播放租约。
// 输入：素材 UUID、预览模式和原片时间；IPC 回传经过校验的播放来源。
// 输出：只交付当前世代的流或错误，不把临时 URL 写进日志。
import { beginVideoPreview, cancelVideoPreview } from "../api/ipc";
import { fileUrl } from "../lib/media";
import type { PreviewMode } from "../types/generated/PreviewMode";
import type { VideoPreviewSession } from "../types/generated/VideoPreviewSession";

const EPOCH_KEY = "clipex.video-preview-epoch";
let epoch = Math.floor(performance.timeOrigin * 1024);
try {
  const previous = Number(sessionStorage.getItem(EPOCH_KEY));
  if (Number.isSafeInteger(previous)) epoch = Math.max(epoch, previous);
} catch { /* Storage is optional; WebView time origin still advances across windows. */ }
let activeEpoch: number | null = null;

export function cancelStream(): void {
  const active = activeEpoch;
  activeEpoch = null;
  if (active !== null) void cancelVideoPreview(active).catch(() => undefined);
}

export async function startStream(
  assetId: string,
  mode: PreviewMode,
  startSec: number,
  forceTranscode: boolean,
): Promise<VideoPreviewSession | null> {
  cancelStream();
  const requestEpoch = ++epoch;
  if (!Number.isSafeInteger(requestEpoch)) throw new Error("预览请求编号无效");
  try { sessionStorage.setItem(EPOCH_KEY, String(requestEpoch)); } catch { /* See above. */ }
  activeEpoch = requestEpoch;
  try {
    const session = await beginVideoPreview({ asset_id: assetId, mode, start_sec: startSec, epoch: requestEpoch, force_transcode: forceTranscode });
    return activeEpoch === requestEpoch ? session : null;
  } catch (error) {
    if (activeEpoch === requestEpoch) throw error;
    return null;
  }
}

export function videoSource(session: VideoPreviewSession): string {
  if (session.route === "direct" && session.native_path) return fileUrl(session.native_path);
  if (session.route !== "direct" && session.url) return session.url;
  throw new Error("预览源不可用");
}
