// 职责：区分派生图故障、当前工具故障与仍待补齐的素材。
// 输入：卡片状态、缓存图加载结果、可选的实际引擎快照。
// 输出：适合小卡片显示的中文原因，不将未知故障误报为工具缺失。
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { MediaEngineHealth } from "../types/generated/MediaEngineHealth";
import type { MediaToolFailure } from "../types/generated/MediaToolFailure";

const causes: Record<MediaToolFailure, string> = {
  missing: "缺失", permission_denied: "执行被拒绝", timed_out: "检测超时", invalid_executable: "无法运行",
  incompatible_protocol: "不支持 fd 协议", cancelled: "检测已取消", invalid_configuration: "配置无效",
};

export function hasDerivedFault(card: AssetCardView, broken: boolean) {
  return (card.media_type === "audio" || card.media_type === "video") &&
    (broken || card.thumb_status === "failed" || card.thumb_status === "unsupported");
}

export function engineFailureReason(label: string, health: MediaEngineHealth | null) {
  for (const key of ["ffmpeg", "ffprobe"] as const) {
    const tool = health?.[key];
    if (tool && !tool.available) return `${label}不可用：${key === "ffmpeg" ? "FFmpeg" : "FFprobe"}${tool.failure ? causes[tool.failure] : "未就绪"}`;
  }
  return null;
}

export function derivedFaultReason(card: AssetCardView, broken: boolean, health: MediaEngineHealth | null) {
  const label = card.media_type === "audio" ? "波形" : "缩略图";
  if (broken) return `${label}缓存读取失败`;
  return engineFailureReason(label, health) ?? (card.thumb_status === "unsupported" ? `${label}不可用：不支持此格式` : `${label}解码失败，请检查编码或引擎`);
}
