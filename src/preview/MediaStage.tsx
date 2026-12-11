// 职责：全应用唯一的 <video> 与 <audio> 实例，以及悬停时附着在卡片上的控制条。
// 输入：preview store（模式、阶段、锚点矩形）与 engine 的注册/控制函数。
// 输出：悬停时覆盖卡片、全屏时居中的同一媒体元素；卸载或失焦时彻底释放。
import { useEffect, useState, type CSSProperties } from "react";
import { AlertTriangle, ExternalLink, Loader2 } from "lucide-react";
import { AudioContainerCover } from "./AudioContainerCover";
import { bindWaveformAudio } from "./AudioWaveform";
import { MediaEngineLink } from "../components/MediaEngineLink";
import { needsVideoSession } from "./videoSession";
import {
  cancelHover,
  controlsLeave,
  registerAudio,
  registerControls,
  registerVideo,
  stopAllPreview,
  togglePause,
} from "./engine";
import { openExternal } from "./helpers";
import { ImageZoom } from "./ImageZoom";
import { useMediaElementKey } from "./mediaElementKey";
import { VolumeSpeakerControl } from "./VolumeSpeakerControl";
import { usePreview, type AnchorRect } from "./store";
import { bindScrubAudio, bindScrubVideo, endScrub, getScrubMedia } from "./scrub";
import { HoverProgress } from "./HoverProgress";

const HIDDEN: CSSProperties = { display: "none" };

function quickVideoStyle(ratio: number): CSSProperties {
  return {
    width: `min(100%, calc((100vh - 136px) * ${ratio}))`,
    aspectRatio: ratio,
    objectFit: "contain",
    zIndex: 60,
  };
}

function overCard(anchor: AnchorRect, visible: boolean): CSSProperties {
  return {
    position: "fixed",
    left: anchor.left,
    top: anchor.top,
    width: anchor.width,
    height: anchor.height,
    objectFit: "cover",
    zIndex: 50,
    pointerEvents: "none",
    opacity: visible ? 1 : 0,
    background: "#000",
  };
}

function registerStageAudio(el: HTMLAudioElement | null): void {
  registerAudio(el);
  bindWaveformAudio(el);
  bindScrubAudio(el);
}

function registerStageVideo(el: HTMLVideoElement | null): void {
  registerVideo(el);
  bindScrubVideo(el);
}

export function MediaStage() {
  const mode = usePreview((s) => s.mode);
  const phase = usePreview((s) => s.phase);
  const kind = usePreview((s) => s.card?.media_type ?? null);
  const showVideo = usePreview((s) => !!s.card && needsVideoSession(s.card) && !s.audioOnly);
  const cardRatio = usePreview((s) => s.card?.width && s.card.height ? s.card.width / s.card.height : 16 / 9);
  const anchor = usePreview((s) => s.anchor);
  const source = usePreview((s) => s.src);
  const videoKey = useMediaElementKey("video");
  const audioKey = useMediaElementKey("audio");
  const [nativeSize, setNativeSize] = useState({ source: "", ratio: 0 });

  useEffect(() => {
    if (mode !== "quicklook" || !showVideo || !source) return;
    const el = getScrubMedia("video");
    if (!(el instanceof HTMLVideoElement)) return;
    const update = () => {
      if (el.getAttribute("src") !== source || el.currentSrc !== el.src || !el.videoHeight) return;
      setNativeSize({ source, ratio: el.videoWidth / el.videoHeight });
    };
    update();
    el.addEventListener("resize", update);
    return () => el.removeEventListener("resize", update);
  }, [showVideo, mode, source, videoKey]);

  useEffect(() => {
    if (mode !== "hover" || phase === "idle" || phase === "fallback") endScrub();
  }, [mode, phase, source]);

  useEffect(() => {
    const onBlur = () => cancelHover();
    const onVisibility = () => {
      if (document.hidden) stopAllPreview();
    };
    window.addEventListener("blur", onBlur);
    window.addEventListener("resize", onBlur);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("resize", onBlur);
      document.removeEventListener("visibilitychange", onVisibility);
      stopAllPreview();
    };
  }, []);

  const streaming = phase === "loading" || phase === "playing";
  const quickVideo = mode === "quicklook" && showVideo && phase === "playing";
  let videoStyle = HIDDEN;
  if (showVideo && streaming) {
    if (mode === "quicklook" && phase === "playing") {
      videoStyle = quickVideoStyle(nativeSize.source === source ? nativeSize.ratio : cardRatio);
    } else if (anchor) videoStyle = overCard(anchor, phase === "playing");
  }

  return (
    <>
      {/* Stage-in lives on this wrapper; the zoomed video element keeps its CSS-variable translate/scale untouched. */}
      <div className={quickVideo ? "pointer-events-none fixed inset-x-[72px] bottom-20 top-14 z-[60] grid animate-stage-in place-items-center overflow-hidden" : "contents"}>
        <video
          key={`video-${videoKey}`}
          ref={registerStageVideo}
          data-singleton="video"
          data-quicklook-content={mode === "quicklook" && showVideo ? "video" : undefined}
          data-quicklook-zoom={quickVideo ? "" : undefined}
          className={quickVideo ? "pointer-events-auto" : undefined}
          draggable={false}
          playsInline
          preload="none"
          disablePictureInPicture
          onClick={mode === "quicklook" ? togglePause : undefined}
          onContextMenu={(event) => event.preventDefault()}
          style={videoStyle}
        />
      </div>
      <audio key={`audio-${audioKey}`} ref={registerStageAudio} data-singleton="audio" preload="none" style={HIDDEN} />
      {mode === "hover" && <HoverControls />}
      {mode === "hover" && kind === "image" && <ImageZoom />}
    </>
  );
}

function HoverControls() {
  const anchor = usePreview((s) => s.anchor);
  const card = usePreview((s) => s.card);
  const phase = usePreview((s) => s.phase);
  const reason = usePreview((s) => s.reason);
  const audioOnly = usePreview((s) => s.audioOnly);
  const cover = usePreview((s) => s.cover);
  if (!anchor || !card || phase === "charging" || phase === "idle") return null;
  const negotiated = needsVideoSession(card);
  const kind = negotiated ? (audioOnly ? "audio" : "video") : card.media_type;
  if (kind === "image" && phase !== "fallback") return null;
  const cardId = card.asset_id;
  return (
    <div
      ref={registerControls}
      onMouseLeave={(e) => controlsLeave(e.relatedTarget)}
      className="pointer-events-none fixed z-[55] flex flex-col items-stretch justify-end"
      style={{
        left: anchor.left,
        top: anchor.top,
        width: anchor.width,
        height: anchor.height,
      }}
    >
      {audioOnly && <AudioContainerCover cover={cover} hover />}
      {((kind === "audio" && phase !== "fallback") || (kind === "video" && phase === "playing")) && (
        <HoverProgress key={`${cardId}-${kind}`} kind={kind} />
      )}
      {phase === "fallback" ? (
        <div className="relative m-1.5 animate-fade-in rounded-ctl border border-line-strong bg-ink-1/95 px-2 py-1.5 text-[11px] leading-snug text-zinc-200 shadow-float">
          <div className="flex items-start gap-1.5">
            <AlertTriangle size={12} className="mt-px shrink-0 text-amber-400" />
            <span title={reason ?? undefined}>{reason}</span>
          </div>
          {negotiated && <MediaEngineLink />}
          {kind !== "image" && (
            <button
              type="button"
              onClick={() => openExternal(cardId)}
              className="pointer-events-auto mt-1 inline-flex items-center gap-1 text-sky-300 hover:text-sky-200"
            >
              <ExternalLink size={11} /> 用系统播放器打开
            </button>
          )}
        </div>
      ) : (
        <div className="relative flex items-center justify-end gap-1 p-1.5">
          {phase === "loading" && <Loader2 size={14}
            className={kind === "audio" ? "animate-spin text-zinc-300" : "mr-auto animate-spin text-zinc-300"} />}
          <VolumeSpeakerControl placement="hover" className="grid size-6 place-items-center rounded-[5px] bg-black/65 text-zinc-100 ring-1 ring-white/10 hover:bg-black/85" />
        </div>
      )}
    </div>
  );
}
