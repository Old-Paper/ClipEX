// 职责：以纯文本渲染发行说明、版本差异和下载入口的共享样式。
// 输入：当前版本与经过后端检查的发行信息。
// 输出：无 HTML 或可点击内容注入的发行摘要。
import type { UpdateRelease } from "../types/generated/UpdateRelease";

export const updatePrimary = "rounded bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-sky-300";
export const updateSecondary = "rounded border border-white/10 px-3 py-1.5 text-zinc-200 hover:bg-white/[0.07] disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-sky-300";

export function UpdateReleaseDetails({ currentVersion, release }: { currentVersion: string; release: UpdateRelease }) {
  return <>
    <dl className="grid grid-cols-[auto_1fr] items-baseline gap-x-3 gap-y-1">
      <dt className="text-zinc-400">当前版本</dt><dd className="break-all font-mono">{currentVersion}</dd>
      <dt className="text-zinc-400">最新版本</dt>
      <dd className="break-all font-mono text-sky-200">
        {release.version}
        {release.prerelease && <span className="ml-2 whitespace-nowrap rounded bg-sky-950 px-1.5 py-0.5 font-sans text-sky-300">Pre-release</span>}
      </dd>
    </dl>
    <div tabIndex={0} role="region" aria-label="更新说明"
      className="max-h-36 overflow-y-auto whitespace-pre-wrap break-words rounded border border-white/[0.08] bg-black/15 p-2 text-zinc-300 focus-visible:outline-2 focus-visible:outline-sky-300">
      {release.summary || "此版本未提供更新说明。"}
    </div>
  </>;
}
