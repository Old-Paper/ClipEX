// 职责：用同一张 WebP 绘制音频双层波形，提供悬停和快速预览的音频定位。
// 输入：单例音频、预览状态和 320×180 WebP URL；不读取音频字节。
// 输出：不拦截拖拽的悬停波形，以及可点按和键盘定位的快速预览波形与进度条。
import { Loader2, Music2 } from "lucide-react";
import { useState, type KeyboardEvent, type MouseEvent } from "react";
import { DerivedMediaFault } from "../components/DerivedMediaFault";
import { hasDerivedFault } from "./mediaFaults";
import { formatDuration } from "../lib/media";
import { togglePause } from "./engine";
import { getPreview, usePreview } from "./store";
import { needsVideoSession } from "./videoSession";

let audio: HTMLAudioElement | null = null;

/** Non-owning reference; engine still owns playback, source changes and cleanup. */
export function bindWaveformAudio(el: HTMLAudioElement | null): void {
  audio = el;
}

function nativeDuration(): number {
  return audio?.hasAttribute("src") && Number.isFinite(audio.duration) && audio.duration > 0
    ? audio.duration
    : 0;
}

function clampFraction(value: number): number {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;
}

function seek(fraction: number, resume: boolean): void {
  const seconds = nativeDuration();
  if (!audio || seconds <= 0) return;
  // Keep the last pixel inside the playable timeline, including in non-looping QuickLook.
  audio.currentTime = Math.min(clampFraction(fraction) * seconds, Math.max(0, seconds - 0.001));
  if (resume && audio.paused) togglePause();
}

function pointerFraction(element: HTMLElement, clientX: number): number | null {
  const bounds = element.getBoundingClientRect();
  return bounds.width > 0 ? (clientX - bounds.left) / bounds.width : null;
}

export function seekHoverAudio(assetId: string, card: HTMLElement, clientX: number): void {
  const state = getPreview();
  if (state.mode !== "hover" || state.card?.asset_id !== assetId || state.timeline ||
      !(state.audioOnly || (state.card.media_type === "audio" && !needsVideoSession(state.card))) ||
      (state.phase !== "loading" && state.phase !== "playing")) return;
  const fraction = pointerFraction(card, clientX);
  if (fraction !== null) seek(fraction, true);
}

function seekQuickLook(fraction: number, resume: boolean): void {
  const state = getPreview();
  if (state.mode === "quicklook" && state.phase === "playing" && state.card?.media_type === "audio") {
    seek(fraction, resume);
  }
}

function seekByPointer(e: MouseEvent<HTMLDivElement>) {
  const fraction = pointerFraction(e.currentTarget, e.clientX);
  if (fraction !== null) seekQuickLook(fraction, true);
}

function seekByKey(e: KeyboardEvent<HTMLDivElement>) {
  const direction = { ArrowLeft: -1, ArrowRight: 1, ArrowDown: -1, ArrowUp: 1 }[e.key];
  if (direction === undefined && e.key !== "Home" && e.key !== "End") return;
  e.preventDefault();
  e.stopPropagation(); // Do not navigate the asset list while the playhead has focus.
  const seconds = nativeDuration();
  if (seconds <= 0) return;
  seekQuickLook(direction ? ((audio?.currentTime ?? 0) + direction * 5) / seconds : e.key === "Home" ? 0 : 1, false);
}

export function AudioWaveform({ hover = false }: { hover?: boolean }) {
  const interactive = !hover;
  const thumb = usePreview((s) => s.thumb);
  const progress = usePreview((s) => hover ? 0 : s.progress);
  const phase = usePreview((s) => s.phase);
  const card = usePreview((s) => s.card);
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  const broken = !!thumb && thumb === failedUrl;
  const seconds = interactive ? nativeDuration() : 0;
  const pct = clampFraction(progress) * 100;
  const fill = hover ? "var(--hover-percent, 0%)" : `${pct}%`;
  const canSeek = interactive && phase === "playing" && seconds > 0;

  if (card && hasDerivedFault(card, broken)) return hover ? null : (
    <div className="waveform-surface grid aspect-video place-items-center rounded-card shadow-float">
      <DerivedMediaFault card={card} broken={broken} />
    </div>
  );
  return (
    <div
      data-waveform={interactive ? "seek" : "hover"}
      className={`waveform-surface isolate overflow-hidden ${
        interactive ? "relative aspect-video rounded-card shadow-float" : "absolute inset-0"
      } ${canSeek ? "cursor-pointer focus-visible:outline-2 focus-visible:outline-sky-400" : "pointer-events-none"}`}
      role={interactive ? "slider" : undefined}
      aria-hidden={interactive ? undefined : true}
      aria-label={interactive ? "音频进度" : undefined}
      aria-disabled={interactive ? !canSeek : undefined}
      aria-valuemin={interactive ? 0 : undefined}
      aria-valuemax={interactive ? 100 : undefined}
      aria-valuenow={interactive ? Math.round(pct) : undefined}
      tabIndex={canSeek ? 0 : undefined}
      onClick={canSeek ? seekByPointer : undefined}
      onKeyDown={canSeek ? seekByKey : undefined}
    >
      {thumb ? (
        <>
          <img src={thumb} alt="" draggable={false} onError={() => setFailedUrl(thumb)} className="pointer-events-none absolute inset-0 size-full opacity-30" />
          <img src={thumb} alt="" draggable={false} className="pointer-events-none absolute inset-0 size-full"
            data-waveform-fill style={{ clipPath: `inset(0 calc(100% - ${fill}) 0 0)` }} />
        </>
      ) : (
        <div className="pointer-events-none absolute inset-0 grid place-items-center text-fg-faint">
          <Music2 className={interactive ? "size-12" : "size-7"} strokeWidth={1.4} />
          <span className="absolute inset-x-0 top-1/2 h-px bg-white/10" />
          <span className="absolute left-0 top-1/2 h-px bg-sky-400" style={{ width: fill }} />
        </div>
      )}
      {interactive && (
        <span
          className="pointer-events-none absolute inset-y-0 w-px bg-sky-200/90 shadow-[0_0_8px_var(--color-accent-ring)]"
          style={{ left: `clamp(0px, ${fill}, calc(100% - 1px))` }}
        />
      )}
    </div>
  );
}

export function AudioWaveformProgress() {
  const progress = usePreview((s) => s.progress);
  const ready = usePreview((s) => s.phase === "playing");
  const canSeek = ready && nativeDuration() > 0;
  const pct = clampFraction(progress) * 100;
  return (
    <div data-waveform-progress role="slider" aria-label="音频进度条" aria-disabled={!canSeek}
      aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct)} tabIndex={canSeek ? 0 : undefined}
      className={`group flex h-5 items-center rounded-ctl focus-visible:outline-2 focus-visible:outline-sky-400 ${canSeek ? "cursor-pointer" : ""}`}
      onClick={canSeek ? seekByPointer : undefined} onKeyDown={canSeek ? seekByKey : undefined}>
      <span className="pointer-events-none relative block h-[3px] w-full rounded-full bg-white/[0.12]">
        <span className="absolute inset-y-0 left-0 rounded-full bg-sky-400" style={{ width: `${pct}%` }} />
        <span aria-hidden="true" style={{ left: `${pct}%` }}
          className="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 scale-0 rounded-full bg-zinc-50 shadow-[0_0_0_1px_rgb(0_0_0/.35),0_2px_6px_rgb(0_0_0/.45)] transition-[scale] duration-200 ease-spring group-hover:scale-100 group-focus-visible:scale-100 group-aria-disabled:hidden" />
      </span>
    </div>
  );
}

export function AudioWaveformTime() {
  const phase = usePreview((s) => s.phase);
  const progress = usePreview((s) => s.progress);
  const indexedMs = usePreview((s) => s.card?.duration_ms);
  const nativeMs = nativeDuration() * 1000;
  const total = nativeMs || indexedMs || 0;
  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 tabular-nums" data-waveform-time>
      {phase === "loading" && <Loader2 className="size-3 animate-spin" aria-label="正在载入音频" />}
      {formatDuration(total * clampFraction(progress))} / {total ? formatDuration(total) : "—"}
    </span>
  );
}
