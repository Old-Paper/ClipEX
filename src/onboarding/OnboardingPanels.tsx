// 职责：呈现引导的模式卡片、可选工具状态及偏好选项。
// 输入：当前模式、环境探测结果与持久化偏好草稿。
// 输出：可键盘操作的选项、说明和复选框。
import { Cloud, FolderOpen, FolderPlus } from "lucide-react";
import type { OnboardingEnvironment } from "../types/generated/OnboardingEnvironment";
import type { OnboardingPreferences } from "../types/generated/OnboardingPreferences";
import type { OnboardingChoice } from "./flow";
import { switchInput } from "../components/settingsUi";

const choices = [
  { id: "existing", label: "挂载已有素材文件夹（推荐）", icon: FolderOpen,
    description: "直接读取硬盘现有目录，零侵入扫描，不复制、不移动、不锁定你的原始文件。" },
  { id: "new", label: "新建空白素材目录", icon: FolderPlus,
    description: "在指定位置创建一个干净的本地素材文件夹并挂载，适合从零开始整理素材。" },
  { id: "rclone", label: "接入 Rclone 同步目录（进阶）", icon: Cloud,
    description: "无需注册官方账号，通过本机 Rclone 接入自有网盘或同步目录。" },
] as const;

const card = "group relative flex cursor-pointer flex-col items-center justify-center gap-2.5 rounded-card border border-line bg-ink-1/70 p-2.5 text-center transition-[translate,box-shadow,border-color,background-color] duration-200 ease-out-quint hover:-translate-y-px hover:border-line-hover hover:shadow-float has-[:checked]:border-sky-400/50 has-[:checked]:bg-accent-soft has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-sky-400 sm:p-3.5";
const ready = "rounded-full border border-emerald-400/25 bg-emerald-400/[0.08] px-1.5 py-px text-[11px] text-emerald-300";
const prefRow = "flex cursor-pointer items-start justify-between gap-4 px-3.5 py-3";
const prefHint = "mt-1 block text-[11px] leading-relaxed text-fg-muted";

export function ChoiceCards({ choice, disabled, onChange }: {
  choice: OnboardingChoice;
  disabled: boolean;
  onChange: (choice: OnboardingChoice) => void;
}) {
  return <fieldset disabled={disabled} className="space-y-3">
    <legend className="mb-2 text-fg-muted">选择一种方式开始整理你的素材</legend>
    <div className="grid grid-cols-3 gap-2.5">
      {choices.map(({ id, label, icon: Icon }) => <label key={id} className={card}>
        <input type="radio" name="onboarding-choice" data-onboarding-choice={id} checked={choice === id}
          onChange={() => onChange(id)} className="absolute inset-0 size-full cursor-pointer opacity-0" />
        <span aria-hidden="true" className="grid size-10 place-items-center rounded-ctl bg-white/[0.04] text-sky-300 transition-colors duration-200 group-has-[:checked]:bg-sky-400/15 group-has-[:checked]:text-sky-200">
          <Icon size={20} aria-hidden="true" className="shrink-0" />
        </span>
        <span className="text-[12px] font-medium leading-relaxed text-zinc-100 sm:text-[13px]">{label}</span>
      </label>)}
    </div>
    <p className="min-h-14 rounded-ctl border border-line bg-ink-0/60 px-3 py-2.5 text-[12px] leading-relaxed text-zinc-300" aria-live="polite">
      {choices.find(({ id }) => id === choice)?.description}
    </p>
  </fieldset>;
}

export function EnvironmentStatus({ value }: { value: OnboardingEnvironment | "unknown" | null }) {
  return <div className="space-y-1 text-[11px] leading-relaxed text-fg-muted" role="status">
    {value === null ? <p>正在检测可选工具 FFmpeg / Rclone…</p> : value === "unknown" ?
      <p>未能检测可选工具；不影响本地挂载。</p> : <>
        {value.ffmpeg_available ? <p>FFmpeg <span className={ready}>已就绪</span></p> :
          <p>媒体引擎未就绪：不影响本地挂载与基础浏览。波形或视频预览不可用时，请在「设置 → 预览 → 媒体引擎（FFmpeg）」中重新检测或指定工具路径。</p>}
        {value.rclone_available ? <p>Rclone <span className={ready}>已就绪</span></p> :
          <p>未检测到 Rclone：本地素材管理完全不受影响；仅在需要云端同步时配置。</p>}
      </>}
  </div>;
}

export function PreferenceFields({ value, disabled, onChange }: {
  value: OnboardingPreferences;
  disabled: boolean;
  onChange: (preferences: OnboardingPreferences) => void;
}) {
  return <fieldset disabled={disabled} className="divide-y divide-line rounded-card border border-line bg-ink-1/60 disabled:opacity-60">
    <label className={prefRow}>
      <span className="text-zinc-100">关闭主窗口时退入系统托盘<span className={prefHint}>
        关窗后自动销毁界面与显存占用，仅留约 10–15 MB 后台常驻，不与 PR / AE / 达芬奇抢内存。
      </span></span>
      <input type="checkbox" data-onboarding-close-to-tray
        checked={value.close_to_tray} className={`${switchInput} mt-0.5`}
        onChange={(event) => onChange({ ...value, close_to_tray: event.currentTarget.checked })} />
    </label>
    <label className={prefRow}>
      <span className="text-zinc-100">自动忽略剪辑伴生文件<span className={prefHint}>
        自动跳过 .xmp 等工程附属文件，保持素材网格清爽，不改动硬盘原文件。
      </span></span>
      <input type="checkbox" data-onboarding-ignore-sidecar-files
        checked={value.ignore_sidecar_files} className={`${switchInput} mt-0.5`}
        onChange={(event) => onChange({ ...value, ignore_sidecar_files: event.currentTarget.checked })} />
    </label>
  </fieldset>;
}
