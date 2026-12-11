// 职责：提供顶栏、悬停和 QuickLook 复用的唯一喇叭交互。
// 输入：全局试听音量偏好、按钮点击与非被动原生滚轮事件。
// 输出：静音切换、准确的 5% 音量步进及按钮内短暂百分比反馈。
import { Volume2, VolumeX } from "lucide-react";
import { useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { feedbackRemaining } from "../lib/volume";
import { activatePreviewAudio } from "./playbackAudio";
import { getPreviewAudio, subscribePreviewAudio, updatePreviewAudio } from "./volumeStore";

export function VolumeSpeakerControl({ placement, className }: {
  placement: "toolbar" | "hover" | "quicklook";
  className: string;
}) {
  const prefs = useSyncExternalStore(subscribePreviewAudio, getPreviewAudio);
  const wrapper = useRef<HTMLButtonElement>(null);
  const [shown, setShown] = useState(false);
  const timer = useRef<number>();
  const percent = prefs.muted ? 0 : prefs.percent;
  const label = prefs.muted ? "取消静音" : "静音";
  const size = placement === "hover" ? 13 : 15;
  const Icon = prefs.muted ? VolumeX : Volume2;

  function showPercent() {
    setShown(true);
    window.clearTimeout(timer.current);
    const adjustedAt = performance.now();
    timer.current = window.setTimeout(() => setShown(false), feedbackRemaining(adjustedAt, performance.now()));
  }

  useLayoutEffect(() => {
    const element = wrapper.current;
    if (!element) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (!event.deltaY) return;
      updatePreviewAudio({ type: "adjust", direction: event.deltaY < 0 ? 1 : -1 });
      activatePreviewAudio();
      showPercent();
    };
    element.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      element.removeEventListener("wheel", onWheel);
      window.clearTimeout(timer.current);
    };
  }, []);

  return (
    <button ref={wrapper} type="button" className={`${className} pointer-events-auto relative isolate overflow-hidden text-white`}
      data-volume-speaker={placement} data-volume-percent={percent}
      aria-label={label} aria-pressed={prefs.muted} aria-description={`试听音量 ${percent}%`}
      title={`${label} · ${percent}%（滚轮调节）`}
      onKeyDown={(event) => { if (event.code === "Space" || event.key === " ") event.stopPropagation(); }}
      onClick={() => { updatePreviewAudio({ type: "toggleMute" }); activatePreviewAudio(); showPercent(); }}>
      <span aria-hidden="true" className="pointer-events-none absolute inset-x-1.5 bottom-[3px] h-[2px] overflow-hidden rounded-full bg-white/10">
        <span className="block h-full rounded-full bg-sky-400 transition-[width] duration-200 ease-out-quint" style={{ width: `${percent}%` }} />
      </span>
      {shown ? <span data-volume-feedback role="status" className="relative z-[1] text-[10px] font-medium tabular-nums text-white">{percent}%</span>
        : <Icon size={size} className="relative z-[1] text-white" aria-hidden="true" />}
    </button>
  );
}
