// 职责：把视频协商结果转换为单例媒体槽、封面、时间轴及安全的错误信息。
// 输入：卡片分类/扩展名、生成的会话契约与未知 IPC 拒绝值。
// 输出：消费端展示字段和中文错误；不透传路径、浏览器异常或临时 URL。
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { IpcError } from "../types/generated/IpcError";
import type { VideoPreviewSession } from "../types/generated/VideoPreviewSession";

export function needsVideoSession(card: Pick<AssetCardView, "media_type" | "ext">): boolean {
  return card.media_type === "video" || (card.media_type === "audio" && card.ext?.toLowerCase() === "m4a");
}

function rasterCover(url: unknown): string | null {
  // Rust verifies a PNG of at most 384 KiB. Do not accept other URLs or data types.
  const prefix = "data:image/png;base64,";
  if (typeof url !== "string" || !url.startsWith(prefix)) return null;
  const data = url.slice(prefix.length);
  if (data.length === 0 || data.length > 512 * 1024 || data.length % 4 !== 0) return null;
  return /^[A-Za-z0-9+/]+={0,2}(?![\s\S])/.test(data) ? url : null;
}

export function videoSessionPresentation(session: VideoPreviewSession) {
  const audioOnly = session.audio_only;
  return {
    slot: audioOnly ? "audio" as const : "video" as const,
    audioOnly,
    cover: audioOnly ? rasterCover(session.cover_data_url) : null,
    timeline: session.route === "live_stream" ? { durationMs: session.duration_ms, startSec: session.start_sec } : null,
    streamError: session.route === "live_stream" ? session.transcode_error : null,
  };
}

export const TRANSCODE_ERROR = "video_transcode_failed";
const TRANSCODE_MESSAGE = /^预览转码失败（编码：(?:[a-z0-9_]{1,64}|未知)\/(?:[a-z0-9_]{1,64}|未知|无视频)）(?![\s\S])/;

export function videoPreviewError(error: unknown, fallback = "无法准备媒体预览"): IpcError {
  if (typeof error !== "object" || error === null || !("code" in error)) {
    return { code: "video_preview_unavailable", message: fallback };
  }
  const { code } = error;
  switch (code) {
    case "video_source_missing":
      return { code, message: "原文件不存在或已被移动" };
    case "video_source_damaged":
      return { code, message: "文件已损坏或为空（0 B），无法预览" };
    case "media_engine_unavailable":
      return { code, message: "媒体引擎不可用：工具缺失、无法运行或构建不兼容" };
    case "video_probe_failed":
      return { code, message: "无法识别媒体流：探测失败，文件可能损坏或格式不受支持" };
    case TRANSCODE_ERROR: {
      const message = error && "message" in error ? error.message : null;
      return {
        code,
        message: typeof message === "string" && TRANSCODE_MESSAGE.test(message)
          ? message : "预览转码失败（编码：未知/未知）",
      };
    }
    default:
      return { code: "video_preview_unavailable", message: fallback };
  }
}
