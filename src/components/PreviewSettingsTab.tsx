// 职责：管理本机试听的响度标准化开关。
// 输入：全局试听偏好及用户切换动作。
// 输出：即时切换试听音频路径，不修改原件或同步设置。
import { MediaEngineCard } from "./MediaEngineCard";
import { useSyncExternalStore } from "react";
import { activatePreviewAudio } from "../preview/playbackAudio";
import { getPreviewAudio, subscribePreviewAudio, updatePreviewAudio } from "../preview/volumeStore";

export function PreviewSettingsTab() {
  const { normalize } = useSyncExternalStore(subscribePreviewAudio, getPreviewAudio);
  return (
    <div className="space-y-3 px-5 py-4">
      <MediaEngineCard />
      <label className="flex items-center gap-2 text-zinc-100">
        <input type="checkbox" data-preview-normalization checked={normalize} className="accent-sky-500"
          aria-describedby="preview-normalization-help" onChange={(event) => {
            updatePreviewAudio({ type: "normalize", enabled: event.currentTarget.checked });
            activatePreviewAudio();
          }} />
        预览统一响度
      </label>
      <p id="preview-normalization-help" className="text-zinc-400">
        仅影响内置试听，目标 −18 LUFS，最高提升 6 dB。开启时启用压缩保护；没有响度资料时保留原增益。
      </p>
      <p className="text-zinc-500">立即生效并保存在此设备，不修改源文件。</p>
    </div>
  );
}
