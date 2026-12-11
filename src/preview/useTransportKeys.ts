// 职责：快速查看中的 Pr 风格走带键：J 后退、K 暂停、L 播放并逐档加速，Home / End 跳到片头片尾。
// 输入：预览状态单例与窗口内唯一的 <video> / <audio>；不创建媒体元素。
// 输出：调用既有 togglePause / seekVideo 或直接调整原生音频位置与倍速；只在快速查看音视频时生效。
import { useEffect } from "react";
import { hasTypingFocus, watchHotkeyComposition } from "../lib/hotkeyProtection";
import { notify } from "../lib/notice";
import { nextShuttleRate, SHUTTLE_BACK_MS, transportKey, type TransportKey } from "../lib/panelHotkeys";
import { seekVideo, togglePause } from "./engine";
import { getPreview, type PreviewState } from "./store";
import { needsVideoSession } from "./videoSession";

function mediaElement(s: PreviewState): HTMLMediaElement | null {
  if (!s.card) return null;
  const audio = needsVideoSession(s.card) ? s.audioOnly : s.card.media_type === "audio";
  return document.querySelector<HTMLMediaElement>(audio ? "audio" : "video");
}

function seekNative(el: HTMLMediaElement | null, target: (seconds: number, now: number) => number) {
  if (!el?.hasAttribute("src") || !Number.isFinite(el.duration) || el.duration <= 0) return;
  el.currentTime = Math.min(Math.max(0, target(el.duration, el.currentTime)), Math.max(0, el.duration - 0.001));
}

function run(action: TransportKey, s: PreviewState) {
  const el = mediaElement(s);
  const video = !!s.card && needsVideoSession(s.card);
  const durationMs = s.timeline?.durationMs ?? s.nativeDurationMs;
  switch (action) {
    case "pause":
      if (!s.paused) togglePause();
      if (el) el.playbackRate = 1;
      break;
    case "forward":
      if (s.paused) {
        if (el) el.playbackRate = 1;
        togglePause();
      } else if (el && !s.timeline) {
        // 实时转码流只按 1× 推送，倍速只作用于原生可解码的素材。
        el.playbackRate = nextShuttleRate(el.playbackRate);
        notify(`播放速度 ${el.playbackRate}×`, "info", 1200);
      }
      break;
    case "back":
      if (video) seekVideo(s.videoPositionMs - SHUTTLE_BACK_MS);
      else seekNative(el, (_, now) => now - SHUTTLE_BACK_MS / 1000);
      break;
    case "start":
      if (video) seekVideo(0);
      else seekNative(el, () => 0);
      break;
    case "end":
      if (video) { if (durationMs > 0) seekVideo(durationMs - 1); }
      else seekNative(el, (seconds) => seconds);
      break;
  }
}

export function useTransportKeys(): void {
  useEffect(() => {
    const composition = watchHotkeyComposition(window);
    const onKey = (e: KeyboardEvent) => {
      const action = transportKey(e);
      if (!action || e.defaultPrevented || composition.isComposing(e)) return;
      const s = getPreview();
      // 快速查看本身是 aria-modal 对话框，所以只让位于叠在它上面的原生对话框（如回收确认）。
      if (s.mode !== "quicklook" || !s.card || hasTypingFocus(e.target, document.activeElement) || document.querySelector("dialog[open]")) return;
      if (!needsVideoSession(s.card) && s.card.media_type !== "audio") return;
      e.preventDefault();
      if (e.repeat && action !== "back") return;
      run(action, s);
    };
    window.addEventListener("keydown", onKey);
    return () => {
      composition.dispose();
      window.removeEventListener("keydown", onKey);
    };
  }, []);
}
