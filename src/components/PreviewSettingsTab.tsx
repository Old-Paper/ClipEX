// 职责：管理本机试听的响度标准化开关。
// 输入：全局试听偏好及用户切换动作。
// 输出：即时切换试听音频路径，不修改原件或同步设置。
import { MediaEngineCard } from "./MediaEngineCard";
import { useSyncExternalStore } from "react";
import { activatePreviewAudio } from "../preview/playbackAudio";
import { getPreviewAudio, subscribePreviewAudio, updatePreviewAudio } from "../preview/volumeStore";
import { hint, panel, row, switchInput, tabBody } from "./settingsUi";

export function PreviewSettingsTab() {
  const { normalize } = useSyncExternalStore(subscribePreviewAudio, getPreviewAudio);
  return (
    <div className={tabBody}>
      <MediaEngineCard />
      <div className={panel}>
        <label className={`${row} cursor-pointer`}>
          <span className="text-zinc-100">预览统一响度</span>
          <input type="checkbox" data-preview-normalization checked={normalize} className={switchInput}
            aria-describedby="preview-normalization-help" onChange={(event) => {
              updatePreviewAudio({ type: "normalize", enabled: event.currentTarget.checked });
              activatePreviewAudio();
            }} />
        </label>
        <div className="space-y-1 border-t border-line px-3.5 py-2.5">
          <p id="preview-normalization-help" className={hint}>
            仅影响内置试听，目标 −18 LUFS，最高提升 6 dB。开启时启用压缩保护；没有响度资料时保留原增益。
          </p>
          <p className="text-[11px] text-fg-faint">立即生效并保存在此设备，不修改源文件。</p>
        </div>
      </div>
    </div>
  );
}
