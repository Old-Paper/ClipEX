// 职责：以纯文本渲染发行说明、版本差异和下载入口的共享样式。
// 输入：当前版本与经过后端检查的发行信息。
// 输出：无 HTML 或可点击内容注入的发行摘要。
import type { UpdateRelease } from "../types/generated/UpdateRelease";
import { btnOutline, btnPrimary } from "../components/settingsUi";

export const updatePrimary = `${btnPrimary} focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400`;
export const updateSecondary = `${btnOutline} focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400`;

export function UpdateReleaseDetails({ currentVersion, release }: { currentVersion: string; release: UpdateRelease }) {
  return <>
    <dl className="grid grid-cols-[auto_1fr] items-baseline gap-x-4 gap-y-1.5 text-[12px]">
      <dt className="text-fg-muted">当前版本</dt><dd className="break-all font-mono text-zinc-200">{currentVersion}</dd>
      <dt className="text-fg-muted">最新版本</dt>
      <dd className="break-all font-mono text-sky-200">
        {release.version}
        {release.prerelease && <span className="ml-2 whitespace-nowrap rounded-full border border-sky-400/25 bg-sky-400/[0.08] px-1.5 py-px font-sans text-[10px] text-sky-300">Pre-release</span>}
      </dd>
    </dl>
    <div tabIndex={0} role="region" aria-label="更新说明"
      className="max-h-36 overflow-y-auto whitespace-pre-wrap break-words rounded-ctl border border-line bg-ink-0/70 px-2.5 py-2 text-[12px] leading-relaxed text-zinc-300 focus-visible:outline-2 focus-visible:outline-sky-400">
      {release.summary || "此版本未提供更新说明。"}
    </div>
  </>;
}
