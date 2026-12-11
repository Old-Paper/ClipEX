// 职责：QuickLook 容器媒体的全长进度、播放与音量控制，不创建媒体元素。
// 输入：原生媒体时长或实时流虚拟时间轴，以及单例播放器状态。
// 输出：拖动预览位置，松开或键盘调整时提交一次跳转。
import { Loader2, Pause, Play } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { formatDuration } from "../lib/media";
import { closeQuickLook, seekVideo, togglePause } from "./engine";
import { usePreview } from "./store";
import { VolumeSpeakerControl } from "./VolumeSpeakerControl";

const BUTTON = "grid size-8 shrink-0 place-items-center rounded-ctl text-zinc-200 hover:bg-white/[0.08] hover:text-white active:scale-[.94]";
const RANGE = "clipex-range min-w-0 disabled:cursor-default";

export function LiveVideoControls() {
  const timeline = usePreview((s) => s.timeline);
  const audioOnly = usePreview((s) => s.audioOnly);
  const position = usePreview((s) => s.videoPositionMs);
  const nativeDuration = usePreview((s) => s.nativeDurationMs);
  const ready = usePreview((s) => s.phase === "playing");
  const paused = usePreview((s) => s.paused);
  const seek = useRef<HTMLInputElement>(null);
  const [draft, setDraft] = useState<number | null>(null);

  useEffect(() => {
    const input = seek.current;
    if (!input) return;
    // React's range onChange fires on each input; the DOM change fires on commit.
    const commit = () => {
      const target = input.valueAsNumber;
      setDraft(null);
      seekVideo(target);
    };
    input.addEventListener("change", commit);
    return () => input.removeEventListener("change", commit);
  }, []);

  const duration = timeline?.durationMs ?? nativeDuration;
  const current = draft ?? position;
  const time = `${formatDuration(current)} / ${duration > 0 ? formatDuration(duration) : "—"}`;
  const value = Math.max(0, Math.min(duration, current));
  const fill = { "--range-fill": `${duration > 0 ? (value / duration) * 100 : 0}%` } as CSSProperties;
  return (
    <div
      data-video-controls={audioOnly ? undefined : ""}
      data-audio-container-controls={audioOnly ? "" : undefined}
      data-live-controls={timeline ? "" : undefined}
      data-quicklook-content={audioOnly ? "audio" : "video"}
      className="absolute inset-x-[72px] bottom-8 z-[61] mx-auto flex max-w-[750px] animate-rise-in items-center gap-2.5 rounded-[10px] border border-line-strong bg-ink-2/95 px-2 py-1.5 text-[12px] text-zinc-300 shadow-float"
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        closeQuickLook();
      }}
    >
      <button type="button" disabled={!ready && !timeline} aria-label={paused ? "播放" : "暂停"} className={`${BUTTON} disabled:opacity-40`} onClick={togglePause}>
        {paused ? <Play size={15} /> : <Pause size={15} />}
      </button>
      <input
        ref={seek}
        type="range"
        data-video-seek
        data-live-seek={timeline ? "" : undefined}
        aria-label="播放进度"
        aria-valuetext={time}
        min={0}
        max={Math.max(0, duration)}
        step="any"
        value={value}
        disabled={duration <= 0}
        className={`${RANGE} flex-1 disabled:opacity-40`}
        style={fill}
        onChange={(e) => setDraft(e.currentTarget.valueAsNumber)}
        onBlur={() => setDraft(null)}
        onPointerCancel={() => setDraft(null)}
      />
      {audioOnly && !ready && <Loader2 className="size-3 shrink-0 animate-spin text-fg-muted" aria-label="正在载入音频" />}
      <span data-video-position data-live-position={timeline ? "" : undefined} className="shrink-0 text-[11px] tabular-nums text-fg-muted" aria-hidden="true">{time}</span>
      <VolumeSpeakerControl placement="quicklook" className={BUTTON} />
    </div>
  );
}
