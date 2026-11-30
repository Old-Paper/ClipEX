// 职责：将统一试听偏好应用到一个媒体装载，按需取得当前素材的综合响度。
// 输入：素材 UUID、单例媒体、浏览器的匿名 CORS 装载结果及用户手势。
// 输出：原生音量或 Web Audio 输出；切换素材后忽略旧探测结果。
import { requestAssetMediaSpecs } from "../hooks/useAssetMediaSpecs";
import { applyAudioGraph, prepareAudioContext, releaseAudioGraph } from "./audioGraph";
import { nativePreviewVolume } from "./loudness";
import { getPreviewAudio, subscribePreviewAudio } from "./volumeStore";

let active: { activate: () => void; refresh: () => void } | null = null;
const refreshOutput = () => active?.refresh();

export function activatePreviewAudio(): void {
  if (getPreviewAudio().normalize) prepareAudioContext(refreshOutput);
  active?.activate();
}

export function bindPlaybackAudio(element: HTMLMediaElement, assetId: string, cors: boolean) {
  let verified = false;
  let attempted = false;
  let lufs: number | null = null;
  let autoplayMuted = false;
  const apply = () => {
    const { percent, muted, normalize } = getPreviewAudio();
    const graph = cors && applyAudioGraph(element, verified, normalize, lufs, percent / 100);
    element.volume = graph ? 1 : nativePreviewVolume(percent, normalize, lufs);
    element.muted = muted || autoplayMuted;
  };
  const sync = () => {
    apply();
    if (!attempted && getPreviewAudio().normalize) {
      attempted = true;
      void requestAssetMediaSpecs(assetId).then((specs) => {
        if (active !== binding) return;
        lufs = specs.kind === "audio" ? specs.integratedLufs
          : specs.kind === "video" ? specs.audio?.integratedLufs ?? null : null;
        apply();
      }, () => undefined);
    }
  };
  const binding = { activate: () => { autoplayMuted = false; sync(); }, refresh: sync };
  active = binding;
  const unsubscribe = subscribePreviewAudio(sync);
  sync();
  return {
    ready: () => {
      verified = cors;
      if (verified && getPreviewAudio().normalize) prepareAudioContext(refreshOutput);
      sync();
    },
    autoplayFallback: () => { autoplayMuted = true; apply(); },
    release: () => {
      unsubscribe();
      if (active === binding) active = null;
      releaseAudioGraph(element);
    },
  };
}
