// 职责：全局单例预览的状态容器（悬停预览与空格全屏共用一份状态，天然互斥）。
// 输入：engine.ts 的状态写入；组件通过选择器订阅所需切片。
// 输出：getPreview/setPreview 与 usePreview 选择器钩子；不触碰 DOM 媒体元素。
import { useSyncExternalStore } from "react";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { PreviewMode } from "../types/generated/PreviewMode";
import type { VirtualTimeline } from "./virtualTimeline";

export type { PreviewMode };
/** charging = hover delay running; loading = IPC/decoder pending; playing = visible stream. */
export type PreviewPhase = "idle" | "charging" | "loading" | "playing" | "fallback";

export interface AnchorRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface PreviewState {
  mode: PreviewMode | null;
  phase: PreviewPhase;
  card: AssetCardView | null;
  anchor: AnchorRect | null;
  /** Verified source of the current generation, never copied to diagnostics. */
  src: string | null;
  /** 320px cover URL shown instantly / as fallback. */
  thumb: string | null;
  reason: string | null;
  errorCode: string | null;
  /** Negotiated audio-only container, distinct from a regular audio waveform. */
  audioOnly: boolean;
  cover: string | null;
  paused: boolean;
  /** Non-null only for live media, which has its own effective timeline. */
  timeline: VirtualTimeline | null;
  forceTranscode: boolean;
  videoPositionMs: number;
  nativeDurationMs: number;
  /** audio playback position 0..1 for the active card. */
  progress: number;
}

export const IDLE: PreviewState = {
  mode: null,
  phase: "idle",
  card: null,
  anchor: null,
  src: null,
  thumb: null,
  reason: null,
  errorCode: null,
  audioOnly: false,
  cover: null,
  paused: false,
  timeline: null,
  forceTranscode: false,
  videoPositionMs: 0,
  nativeDurationMs: 0,
  progress: 0,
};

let state: PreviewState = IDLE;
const listeners = new Set<() => void>();

export function getPreview(): PreviewState {
  return state;
}

export function setPreview(next: PreviewState | ((prev: PreviewState) => PreviewState)): void {
  const value = typeof next === "function" ? next(state) : next;
  if (value === state) return;
  state = value;
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Selector must return a primitive or a stable reference to avoid needless re-renders. */
export function usePreview<T>(selector: (s: PreviewState) => T): T {
  return useSyncExternalStore(subscribe, () => selector(state));
}

export function isActiveCard(s: PreviewState, assetId: string): boolean {
  return s.card?.asset_id === assetId;
}
