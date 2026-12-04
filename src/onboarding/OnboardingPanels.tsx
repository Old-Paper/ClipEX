// 职责：呈现引导的模式卡片、可选工具状态及偏好选项。
// 输入：当前模式、环境探测结果与持久化偏好草稿。
// 输出：可键盘操作的选项、说明和复选框。
import { Cloud, FolderOpen, FolderPlus } from "lucide-react";
import type { OnboardingEnvironment } from "../types/generated/OnboardingEnvironment";
import type { OnboardingPreferences } from "../types/generated/OnboardingPreferences";
import type { OnboardingChoice } from "./flow";

const choices = [
  { id: "existing", label: "挂载已有素材文件夹（推荐）", icon: FolderOpen,
    description: "直接读取硬盘现有目录，零侵入扫描，不复制、不移动、不锁定你的原始文件。" },
  { id: "new", label: "新建空白素材目录", icon: FolderPlus,
    description: "在指定位置创建一个干净的本地素材文件夹并挂载，适合从零开始整理素材。" },
  { id: "rclone", label: "接入 Rclone 同步目录（进阶）", icon: Cloud,
    description: "无需注册官方账号，通过本机 Rclone 接入自有网盘或同步目录。" },
] as const;

export function ChoiceCards({ choice, disabled, onChange }: {
  choice: OnboardingChoice;
  disabled: boolean;
  onChange: (choice: OnboardingChoice) => void;
}) {
  return <fieldset disabled={disabled} className="space-y-3">
    <legend className="mb-2 text-slate-300">选择一种方式开始整理你的素材</legend>
    <div className="grid grid-cols-3 gap-2">
      {choices.map(({ id, label, icon: Icon }) => <label key={id}
        className="relative flex cursor-pointer flex-col items-center justify-center gap-2 rounded-lg border border-white/10 bg-[#1c212a] p-2 text-center hover:border-sky-400/50 has-[:checked]:border-sky-400/80 has-[:checked]:bg-sky-950/40 has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-sky-400 sm:p-3">
        <input type="radio" name="onboarding-choice" data-onboarding-choice={id} checked={choice === id}
          onChange={() => onChange(id)} className="absolute inset-0 size-full cursor-pointer opacity-0" />
        <Icon size={22} aria-hidden="true" className="shrink-0 text-sky-300" />
        <span className="text-xs font-medium leading-relaxed text-slate-100 sm:text-sm">{label}</span>
      </label>)}
    </div>
    <p className="min-h-14 rounded-md border border-white/10 bg-black/15 p-3 text-xs leading-relaxed text-slate-300" aria-live="polite">
      {choices.find(({ id }) => id === choice)?.description}
    </p>
  </fieldset>;
}

export function EnvironmentStatus({ value }: { value: OnboardingEnvironment | "unknown" | null }) {
  return <div className="space-y-1 text-xs leading-relaxed text-slate-400" role="status">
    {value === null ? <p>正在检测可选工具 FFmpeg / Rclone…</p> : value === "unknown" ?
      <p>未能检测可选工具；不影响本地挂载。</p> : <>
        {value.ffmpeg_available ? <p>FFmpeg <span className="rounded bg-emerald-950/60 px-1.5 py-0.5 text-emerald-300">已就绪</span></p> :
          <p>媒体引擎未就绪：不影响本地挂载与基础浏览。波形或视频预览不可用时，请在「设置 → 预览 → 媒体引擎（FFmpeg）」中重新检测或指定工具路径。</p>}
        {value.rclone_available ? <p>Rclone <span className="rounded bg-emerald-950/60 px-1.5 py-0.5 text-emerald-300">已就绪</span></p> :
          <p>未检测到 Rclone：本地素材管理完全不受影响；仅在需要云端同步时配置。</p>}
      </>}
  </div>;
}

export function PreferenceFields({ value, disabled, onChange }: {
  value: OnboardingPreferences;
  disabled: boolean;
  onChange: (preferences: OnboardingPreferences) => void;
}) {
  return <fieldset disabled={disabled} className="space-y-3 rounded-lg border border-white/10 bg-[#1c212a] p-3">
    <label className="flex items-start gap-2"><input type="checkbox" data-onboarding-close-to-tray
      checked={value.close_to_tray} className="mt-1 accent-sky-500"
      onChange={(event) => onChange({ ...value, close_to_tray: event.currentTarget.checked })} />
      <span>关闭主窗口时退入系统托盘<span className="mt-1 block text-xs leading-relaxed text-slate-400">
        关窗后自动销毁界面与显存占用，仅留约 10–15 MB 后台常驻，不与 PR / AE / 达芬奇抢内存。
      </span></span>
    </label>
    <label className="flex items-start gap-2"><input type="checkbox" data-onboarding-ignore-sidecar-files
      checked={value.ignore_sidecar_files} className="mt-1 accent-sky-500"
      onChange={(event) => onChange({ ...value, ignore_sidecar_files: event.currentTarget.checked })} />
      <span>自动忽略剪辑伴生文件<span className="mt-1 block text-xs leading-relaxed text-slate-400">
        自动跳过 .xmp 等工程附属文件，保持素材网格清爽，不改动硬盘原文件。
      </span></span>
    </label>
  </fieldset>;
}
