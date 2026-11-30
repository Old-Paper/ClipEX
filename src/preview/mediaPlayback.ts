// 职责：绑定已选源与单例媒体，处理浏览器加载、自动播放和释放。
// 输入：engine 的播放世代、媒体源、CORS 模式与初始暂停设置。
// 输出：只允许当前装载的媒体事件更新预览；释放时暂停、移除源并重载。
import { bindPlaybackAudio } from "./playbackAudio";
import { getPreview, setPreview } from "./store";
import { timelinePosition } from "./virtualTimeline";
import { needsVideoSession } from "./videoSession";

const LOAD_TIMEOUT_MS = 6000;
interface PlaybackOptions {
  src: string;
  assetId: string;
  cors: boolean;
  loop: boolean;
  paused: boolean;
  onFailure: (reason: string, ready: boolean) => void;
}
interface PlaybackBinding {
  el: HTMLMediaElement;
  cleanup: () => void;
}
let binding: PlaybackBinding | null = null;

export function releaseMedia(el: HTMLMediaElement | null): void {
  if (!el) return;
  el.pause();
  if (binding?.el === el) {
    binding.cleanup();
    binding = null;
  }
  if (el.hasAttribute("src")) {
    el.removeAttribute("src");
    el.load();
  }
}

export function playMedia(el: HTMLMediaElement, options: PlaybackOptions): void {
  const { src, assetId, cors, loop, paused, onFailure } = options;
  const current = () => binding === next && el.getAttribute("src") === src;
  const selected = () => current() && el.currentSrc === el.src;
  const output = bindPlaybackAudio(el, assetId, cors);
  let watchdog: number;
  let ready = false;
  const updateTime = () => {
    if (!selected() || el.readyState < HTMLMediaElement.HAVE_CURRENT_DATA) return;
    const s = getPreview();
    if (s.mode === "quicklook" && s.card && needsVideoSession(s.card)) {
      const videoPositionMs = s.timeline ? timelinePosition(s.timeline, el.currentTime) : el.currentTime * 1000;
      const nativeDurationMs = Number.isFinite(el.duration) ? el.duration * 1000 : 0;
      if (s.videoPositionMs !== videoPositionMs || s.nativeDurationMs !== nativeDurationMs) {
        setPreview({ ...s, videoPositionMs, nativeDurationMs });
      }
    } else if (s.card?.media_type === "audio") {
      setPreview({ ...s, progress: el.duration > 0 ? el.currentTime / el.duration : 0 });
    }
  };
  const onReady = () => {
    if (!selected() || el.readyState < HTMLMediaElement.HAVE_CURRENT_DATA) return;
    ready = true;
    output.ready();
    window.clearTimeout(watchdog);
    setPreview((s) => (s.phase === "loading" ? { ...s, phase: "playing" } : s));
    updateTime();
  };
  const onError = () => {
    // A released element's queued event must not fail a newly assigned source.
    if (!current() || !el.error || (el.currentSrc && !selected())) return;
    onFailure("解码失败：文件可能已损坏或编码不受支持", ready);
  };
  const onState = () => {
    if (!selected()) return;
    setPreview((s) => s.paused === el.paused ? s : { ...s, paused: el.paused });
  };
  const events = {
    loadeddata: onReady,
    error: onError,
    timeupdate: updateTime,
    durationchange: updateTime,
    ended: onState,
    play: onState,
    pause: onState,
  };
  const next: PlaybackBinding = {
    el,
    cleanup: () => {
      output.release();
      window.clearTimeout(watchdog);
      for (const [event, handler] of Object.entries(events)) el.removeEventListener(event, handler);
    },
  };
  binding = next;
  for (const [event, handler] of Object.entries(events)) el.addEventListener(event, handler);
  if (cors) el.crossOrigin = "anonymous";
  else el.removeAttribute("crossorigin");
  el.loop = loop;
  // Paused live seeks still have to decode a frame before replacing the thumbnail.
  el.preload = paused ? "auto" : "none";
  el.src = src;
  watchdog = window.setTimeout(() => {
    if (current()) onFailure("加载超时：暂时无法读取视频或音频", ready);
  }, LOAD_TIMEOUT_MS);
  if (paused) {
    el.load();
    return;
  }
  void el.play().catch((err: unknown) => {
    if (!current()) return;
    if (err instanceof DOMException && err.name === "NotAllowedError" && !el.muted) {
      // Browser autoplay policy may temporarily silence this load, not the user preference.
      output.autoplayFallback();
      void el.play().catch(() => undefined);
    }
    // Decode failures surface through the media error event or watchdog.
  });
}
