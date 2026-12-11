// 职责：统一显示悬停音视频的播放位置，并使音频波形与进度条同步。
// 输入：已挂载的媒体单例、当前源、媒体时间事件和索引时长。
// 输出：不拦截指针的波形、细进度条、贯穿缩略图的播放头和当前 / 总时长。
import { useEffect, useRef, useState } from "react";
import { formatDuration } from "../lib/media";
import { AudioWaveform } from "./AudioWaveform";
import { useMediaElementKey } from "./mediaElementKey";
import { getScrubMedia } from "./scrub";
import { usePreview } from "./store";
import { timelinePosition } from "./virtualTimeline";

const EVENTS = ["loadedmetadata", "durationchange", "play", "pause", "seeking", "seeked", "ended"] as const;

export function HoverProgress({ kind }: { kind: "audio" | "video" }) {
  const mediaKey = useMediaElementKey(kind);
  const source = usePreview((s) => s.src);
  const audioOnly = usePreview((s) => s.audioOnly);
  const timeline = usePreview((s) => s.timeline);
  const indexedMs = usePreview((s) => s.card?.duration_ms);
  const surface = useRef<HTMLDivElement>(null);
  const [time, setTime] = useState({ currentMs: 0, durationMs: 0 });
  useEffect(() => {
    const el = getScrubMedia(kind);
    const node = surface.current;
    if (!el || !node || !source) return;
    let frame = 0;
    let lastPct = -1;
    let lastCurrentMs = -1;
    let lastDurationMs = -1;
    function update() {
      if (!el || !node) return;
      window.cancelAnimationFrame(frame);
      if (el.getAttribute("src") !== source || (el.currentSrc && el.currentSrc !== el.src)) return;
      const nativeMs = Number.isFinite(el.duration) && el.duration > 0 ? el.duration * 1000 : 0;
      const duration = timeline?.durationMs || nativeMs || indexedMs || 0;
      const current = timeline ? timelinePosition(timeline, el.currentTime)
        : Number.isFinite(el.currentTime) ? el.currentTime * 1000 : 0;
      const pct = duration > 0 ? Math.max(0, Math.min(100, current / duration * 100)) : 0;
      if (pct !== lastPct) {
        node.style.setProperty("--hover-percent", `${pct}%`);
        lastPct = pct;
      }
      const currentMs = Math.round(current / 1000) * 1000;
      const durationMs = Math.round(duration);
      if (currentMs !== lastCurrentMs || durationMs !== lastDurationMs) {
        setTime({ currentMs, durationMs });
        lastCurrentMs = currentMs;
        lastDurationMs = durationMs;
      }
      if (!el.paused && !el.ended) frame = window.requestAnimationFrame(update);
    }
    update();
    for (const event of EVENTS) el.addEventListener(event, update);
    return () => {
      window.cancelAnimationFrame(frame);
      for (const event of EVENTS) el.removeEventListener(event, update);
    };
  }, [kind, mediaKey, source, timeline, indexedMs]);

  const totalMs = time.durationMs || indexedMs || 0;
  const pct = "var(--hover-percent, 0%)";
  return (
    <div ref={surface} aria-hidden="true" data-hover-progress={kind}
      data-video-hover-progress={kind === "video" ? true : undefined}
      className="pointer-events-none absolute inset-0">
      {kind === "audio" && !audioOnly && <AudioWaveform hover />}
      <div className="absolute inset-x-0 bottom-0 h-[3px] bg-white/20">
        <span className="block h-full rounded-r-full bg-sky-400 shadow-[0_0_6px_var(--color-accent-ring)]" data-hover-progress-fill style={{ width: pct }} />
      </div>
      <span className="absolute inset-y-0 w-px bg-sky-100/90 shadow-[0_0_4px_var(--color-accent-ring)]" data-hover-playhead
        style={{ left: `clamp(0px, ${pct}, calc(100% - 1px))` }} />
      <span className="absolute bottom-1.5 left-1.5 rounded-[5px] bg-black/65 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-100 ring-1 ring-white/10"
        data-waveform-time={kind === "audio" ? true : undefined}>
        {formatDuration(time.currentMs)} / {totalMs ? formatDuration(totalMs) : "—"}
      </span>
    </div>
  );
}
