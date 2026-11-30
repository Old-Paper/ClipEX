// 职责：把实时流的局部播放时钟换算为原片的全长时间轴。
// 输入：后端给出的流起点、完整时长（毫秒）及当前媒体时间（秒）。
// 输出：安全的显示时间和可发送给后端的跳转位置（秒）。
export interface VirtualTimeline {
  startSec: number;
  durationMs: number;
}

export function timelinePosition(timeline: VirtualTimeline, currentSec: number): number {
  const offsetMs = Math.max(0, Number.isFinite(currentSec) ? currentSec : 0) * 1000;
  const positionMs = timeline.startSec * 1000 + offsetMs;
  return timeline.durationMs > 0 ? Math.min(positionMs, timeline.durationMs) : positionMs;
}

export function seekStartSec(timeline: VirtualTimeline, targetMs: number): number | null {
  if (!Number.isFinite(targetMs) || !Number.isFinite(timeline.durationMs) || timeline.durationMs <= 0) return null;
  // The endpoint has no frame. Keep the final frame reachable without asking for EOF.
  return Math.max(0, Math.min(targetMs, timeline.durationMs - 100)) / 1000;
}
