// 职责：仅对当前可播放的悬停单例调度水平搓动，不拥有媒体来源或生命周期。
// 输入：MediaStage 的媒体句柄、卡片内指针坐标、按钮与 OLE 状态。
// 输出：经过首动阈值与分媒体节流的 currentTime 写入。
import { getPreview } from "./store";
import { needsVideoSession } from "./videoSession";

let video: HTMLVideoElement | null = null;
let audio: HTMLAudioElement | null = null;
let gesture: { id: string; origin: number; moved: boolean; lastSeek: number } | null = null;
let timer: number | undefined;
let pending: number | null = null;

export function bindScrubVideo(el: HTMLVideoElement | null) {
  video = el;
  endScrub();
}

export function bindScrubAudio(el: HTMLAudioElement | null) {
  audio = el;
  endScrub();
}

export function getScrubMedia(kind: "audio" | "video") {
  return kind === "audio" ? audio : video;
}

export function endScrub(id?: string) {
  if (id && gesture?.id !== id) return;
  window.clearTimeout(timer);
  timer = undefined;
  pending = null;
  gesture = null;
}

export function trackScrubOrigin(id: string, x: number) {
  endScrub();
  gesture = { id, origin: x, moved: false, lastSeek: -Infinity };
}

function readyMedia(id: string) {
  const s = getPreview();
  if (s.mode !== "hover" || s.phase !== "playing" || s.card?.asset_id !== id || s.timeline) return null;
  const el = needsVideoSession(s.card) ? (s.audioOnly ? audio : video)
    : s.card.media_type === "audio" ? audio : null;
  return el && el.hasAttribute("src") && !el.paused && el.readyState >= 1 &&
    Number.isFinite(el.duration) && el.duration > 0 ? el : null;
}

export function moveScrub(id: string, card: HTMLElement, x: number, y: number, buttons: number, isDragging: () => boolean) {
  const el = readyMedia(id);
  if (buttons !== 0 || isDragging()) { endScrub(id); return; }
  if (!el || gesture?.id !== id) { trackScrubOrigin(id, x); return; }
  const rect = card.getBoundingClientRect();
  if (!rect.width || x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) { endScrub(id); return; }
  if (!gesture.moved && Math.abs(x - gesture.origin) < 4) return;
  gesture.moved = true;
  pending = Math.max(0, Math.min(1, (x - rect.left) / rect.width));
  if (timer !== undefined) return;

  const active = gesture;
  const source = el.getAttribute("src");
  function seek() {
    timer = undefined;
    const value = pending;
    pending = null;
    if (value === null || gesture !== active || isDragging() || !el || el.getAttribute("src") !== source || readyMedia(id) !== el) return;
    active.lastSeek = performance.now();
    el.currentTime = Math.min(value * el.duration, Math.max(0, el.duration - 0.001));
  }
  const delay = (el === video ? 70 : 30) - (performance.now() - active.lastSeek);
  if (delay <= 0) seek();
  else timer = window.setTimeout(seek, delay);
}
