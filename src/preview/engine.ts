// 职责：控制悬停与快速预览的计时、世代、装载和取消。
// 输入：卡片事件、单例媒体、后端选出的播放路线与用户控制。
// 输出：当前预览状态；离开或换源时立即撤销请求并释放媒体。
import { readEngineHealth } from "../api/mediaEngine";
import { engineFailureReason } from "./mediaFaults";
import { resolveAssetPath } from "../api/ipc";
import type { IpcError } from "../types/generated/IpcError";
import type { AssetCardView } from "../types/generated/AssetCardView";
import { fileUrl, isProfessionalStill, thumbUrl } from "../lib/media";
import { hasAudioSource } from "./audioGraph";
import { isCorsPreviewSource } from "./loudness";
import { replaceMediaElement } from "./mediaElementKey";
import { playMedia, releaseMedia } from "./mediaPlayback";
import { activatePreviewAudio } from "./playbackAudio";
import { getCachedPath, invalidatePath, PREFETCH_DELAY_MS, prefetchPath } from "./pathCache";
import { getPreview, IDLE, setPreview, type PreviewState } from "./store";
import { cancelStream, startStream, videoSource } from "./streamClient";
import { loadStillPreview } from "./stillPreview";
import { seekStartSec } from "./virtualTimeline";
import { needsVideoSession, videoPreviewError, videoSessionPresentation } from "./videoSession";

export const HOVER_DELAY_MS = 180;
let videoEl: HTMLVideoElement | null = null;
let audioEl: HTMLAudioElement | null = null;
let controlsEl: HTMLElement | null = null;
let anchorEl: HTMLElement | null = null;
let thumbsRoot: string | null = null;
let chargeTimer: number | undefined;
let prefetchTimer: number | undefined;
/** Request generation also protects non-video path IPC and timers. */
let generation = 0;
let stillRequest: AbortController | null = null;


export function setThumbsRoot(root: string | null): void {
  thumbsRoot = root;
}

function previewable(card: AssetCardView): boolean {
  return card.media_type === "image" || card.media_type === "video" || card.media_type === "audio";
}

function stopAll(): number {
  window.clearTimeout(chargeTimer);
  window.clearTimeout(prefetchTimer);
  chargeTimer = undefined;
  prefetchTimer = undefined;
  generation += 1;
  stillRequest?.abort();
  stillRequest = null;
  cancelStream();
  releaseMedia(videoEl);
  releaseMedia(audioEl);
  return generation;
}

/** Cancel any hover preview (leave, scroll, menu, dialog, blur). Quick Look is untouched. */
export function cancelHover(): void {
  if (getPreview().mode === "hover") stopAllPreview();
}

export function stopAllPreview(): void {
  stopAll();
  anchorEl = null;
  setPreview(IDLE);
}

export function hoverEnter(card: AssetCardView, el: HTMLElement): void {
  const s = getPreview();
  if (s.mode === "quicklook") return;
  if (s.mode === "hover" && s.card?.asset_id === card.asset_id) return;
  const gen = stopAll();
  anchorEl = el;
  if (!previewable(card)) {
    setPreview(IDLE);
    return;
  }
  setPreview({ ...IDLE, mode: "hover", phase: "charging", card });
  if (!needsVideoSession(card) && !isProfessionalStill(card.ext)) {
    prefetchTimer = window.setTimeout(() => {
      if (gen === generation) void prefetchPath(card.asset_id).catch(() => undefined);
    }, PREFETCH_DELAY_MS);
  }
  chargeTimer = window.setTimeout(() => void fireHover(gen), HOVER_DELAY_MS);
}

export function hoverLeave(assetId: string, related: EventTarget | null): void {
  const s = getPreview();
  if (s.mode !== "hover" || s.card?.asset_id !== assetId) return;
  if (related instanceof Node && controlsEl?.contains(related)) return;
  cancelHover();
}

export function controlsLeave(related: EventTarget | null): void {
  if (getPreview().mode !== "hover") return;
  if (related instanceof Node && anchorEl?.contains(related)) return;
  cancelHover();
}

async function fireHover(gen: number): Promise<void> {
  chargeTimer = undefined;
  const s = getPreview();
  if (gen !== generation || s.mode !== "hover" || !s.card) return;
  const box = anchorEl?.querySelector<HTMLElement>("[data-thumb]") ?? anchorEl;
  if (!box || !box.isConnected) return cancelHover();
  const r = box.getBoundingClientRect();
  if (r.width === 0 || r.bottom <= 0 || r.top >= window.innerHeight) return cancelHover();
  const anchor = { left: r.left, top: r.top, width: r.width, height: r.height };
  setPreview({ ...s, phase: "loading", anchor, thumb: thumbUrl(thumbsRoot, s.card) });
  if (needsVideoSession(s.card)) {
    void startVideo(gen, 0);
    return;
  }
  if (isProfessionalStill(s.card.ext)) {
    if (getPreview().thumb) setPreview((current) => ({ ...current, phase: "playing" }));
    else fallback(gen, "此素材尚无可用缩略图");
    return;
  }
  const id = s.card.asset_id;
  const path = getCachedPath(id) ?? await prefetchPath(id).catch(() => null);
  if (gen !== generation) return;
  if (path !== null) startFile(gen, s.card, path);
  else await resolveAndStart(gen, id);
}

async function resolveAndStart(gen: number, assetId: string): Promise<void> {
  try {
    const { card, abs_path } = await resolveAssetPath(assetId);
    if (gen === generation) startFile(gen, card, abs_path);
  } catch {
    fallback(gen, "无法访问原文件");
  }
}

function fallback(gen: number, reason: string, errorCode: string | null = null): void {
  if (gen !== generation) return;
  stopAll();
  setPreview((s) => ({
    ...s,
    phase: "fallback",
    reason,
    errorCode,
    src: null,
    timeline: null,
  }));
}

async function startVideo(gen: number, startSec: number, forceTranscode = false): Promise<void> {
  const { card, mode } = getPreview();
  if (!card || !mode) return;
  try {
    const session = await startStream(card.asset_id, mode, startSec, forceTranscode);
    if (!session || gen !== generation) return;
    const src = videoSource(session);
    const { slot, timeline, audioOnly, cover, streamError } = videoSessionPresentation(session);
    const base = {
      ...getPreview(), src, timeline, audioOnly, cover, forceTranscode,
      nativeDurationMs: 0,
      videoPositionMs: (timeline?.startSec ?? 0) * 1000,
    };
    const retry = session.route !== "live_stream" && !forceTranscode ? () => {
      const current = getPreview();
      const next = stopAll();
      setPreview({ ...current, phase: "loading", src: null, forceTranscode: true });
      void startVideo(next, current.videoPositionMs / 1000, true);
    } : null;
    play(gen, slot, src, base, mode === "hover" && !timeline, streamError, retry);
  } catch (error) {
    const { code, message } = videoPreviewError(error);
    const detail = code === "media_engine_unavailable" && gen === generation
      ? engineFailureReason("预览", await readEngineHealth().catch(() => null)) : null;
    fallback(gen, detail ?? message, code);
  }
}

function startFile(gen: number, card: AssetCardView, path: string): void {
  const src = fileUrl(path);
  const base: PreviewState = { ...getPreview(), card, src };
  if (card.media_type === "image") {
    setPreview({ ...base, phase: "playing" });
  } else if (card.media_type === "audio") {
    const hover = base.mode === "hover";
    play(gen, "audio", src, base, hover);
  } else {
    fallback(gen, "此格式没有内置预览");
  }
}

function play(
  gen: number, slot: "video" | "audio", src: string, base: PreviewState, loop: boolean,
  streamError: IpcError | null = null, retry: (() => void) | null = null, cors = isCorsPreviewSource(src),
): void {
  const currentElement = () => slot === "video" ? videoEl : audioEl;
  const previous = currentElement();
  releaseMedia(previous);
  if (previous && !cors && hasAudioSource(previous)) replaceMediaElement(slot);
  const el = currentElement();
  if (!el || !base.card) return fallback(gen, "预览器尚未就绪");
  const assetId = base.card.asset_id;
  setPreview({ ...base, phase: "loading", progress: 0 });
  playMedia(el, {
    src, assetId, cors, paused: base.paused, loop,
    onFailure: (reason, ready) => {
      if (gen !== generation) return;
      // A CORS failure must not turn an otherwise decodable source into silence.
      if (cors && !ready) return play(gen, slot, src, getPreview(), loop, streamError, retry, false);
      if (retry) return retry();
      if (slot === "audio" && !base.audioOnly) invalidatePath(assetId);
      const error = streamError && videoPreviewError(streamError, reason);
      fallback(gen, error?.message ?? reason, error?.code);
    },
  });
}

/** Stable callback refs: MediaStage mounts exactly one <video> and one <audio>. */
export function registerVideo(el: HTMLVideoElement | null): void {
  releaseMedia(videoEl);
  videoEl = el;
}

export function registerAudio(el: HTMLAudioElement | null): void {
  releaseMedia(audioEl);
  audioEl = el;
}

export function registerControls(el: HTMLElement | null): void {
  controlsEl = el;
}

function activeElement(s: PreviewState): HTMLMediaElement | null {
  if (s.card && needsVideoSession(s.card)) return s.audioOnly ? audioEl : videoEl;
  if (s.card?.media_type === "audio") return audioEl;
  return null;
}

export function togglePause(): void {
  activatePreviewAudio();
  const s = getPreview();
  const el = activeElement(s);
  if (el?.hasAttribute("src")) {
    if (el.paused) void el.play().catch(() => undefined);
    else el.pause();
    setPreview({ ...s, paused: el.paused });
  } else if (s.timeline) {
    setPreview({ ...s, paused: !s.paused });
  }
}

export function seekVideo(targetMs: number): void {
  const s = getPreview();
  if (s.mode !== "quicklook" || !s.card || !needsVideoSession(s.card) || !Number.isFinite(targetMs)) return;
  if (!s.timeline) {
    const el = activeElement(s);
    if (el?.hasAttribute("src") && s.nativeDurationMs > 0) {
      el.currentTime = Math.min(s.nativeDurationMs, Math.max(0, targetMs)) / 1000;
      setPreview({ ...s, videoPositionMs: el.currentTime * 1000 });
    }
    return;
  }
  const startSec = seekStartSec(s.timeline, targetMs);
  if (startSec === null) return;
  const gen = stopAll();
  setPreview({ ...s, phase: "loading", src: null, videoPositionMs: startSec * 1000 });
  void startVideo(gen, startSec, s.forceTranscode);
}

/** Space Quick Look: abort any hover stream and reuse the same singleton elements. */
export function openQuickLook(card: AssetCardView): void {
  const gen = stopAll();
  anchorEl = null;
  if (card.media_type === "audio" || card.media_type === "video") activatePreviewAudio();
  setPreview({ ...IDLE, mode: "quicklook", phase: "loading", card, thumb: thumbUrl(thumbsRoot, card) });
  if (needsVideoSession(card)) void startVideo(gen, 0);
  else if (isProfessionalStill(card.ext)) void startStill(gen, card.asset_id);
  else void resolveAndStart(gen, card.asset_id);
}

async function startStill(gen: number, id: string): Promise<void> {
  const request = new AbortController();
  stillRequest = request;
  const result = await loadStillPreview(id, request.signal);
  if (gen !== generation || request.signal.aborted) return;
  stillRequest = null;
  if (!result) return;
  if ("reason" in result) fallback(gen, result.reason);
  else setPreview((current) => ({ ...current, phase: "playing", src: result.url }));
}

export function closeQuickLook(): void {
  if (getPreview().mode === "quicklook") stopAllPreview();
}
