// 职责：在工具栏设置旁提供非模态的更新提示与版本操作。
// 输入：共享的可见更新候选、后端链接和忽略版本命令。
// 输出：可用键盘打开和关闭、可轻点外部关闭的发行说明浮层。
import { ArrowUpCircle, X } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import type { UpdateRelease } from "../types/generated/UpdateRelease";
import { useUpdate } from "./UpdateProvider";
import { updateIpc } from "./updateIpc";
import { UpdateReleaseDetails, updatePrimary, updateSecondary } from "./UpdateReleaseDetails";

export function UpdateBadge() {
  const { badge, checking, ignore, saving, settings } = useUpdate();
  if (!badge || !settings) return null;
  return <ReleaseBadge key={badge.version} release={badge} currentVersion={settings.current_version}
    ignore={() => ignore(badge.version)} busy={saving || checking} />;
}

function ReleaseBadge({ release, currentVersion, ignore, busy }: {
  release: UpdateRelease;
  currentVersion: string;
  ignore: () => Promise<void>;
  busy: boolean;
}) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const popover = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [error, setError] = useState("");
  const [opening, setOpening] = useState(false);

  useEffect(() => {
    const element = popover.current;
    const toggled = () => setOpen(!!element?.matches(":popover-open"));
    element?.addEventListener("toggle", toggled);
    return () => element?.removeEventListener("toggle", toggled);
  }, []);

  function toggle() {
    const trigger = button.current;
    const element = popover.current;
    if (!trigger || !element) return;
    if (element.matches(":popover-open")) {
      element.hidePopover();
      return;
    }
    const rect = trigger.getBoundingClientRect();
    element.style.top = `${rect.bottom + 6}px`;
    element.style.right = `${Math.max(8, window.innerWidth - rect.right)}px`;
    setError("");
    element.showPopover();
    element.focus();
  }

  async function download() {
    setOpening(true);
    setError("");
    try { await updateIpc.open(release.url); }
    catch { setError("无法打开下载页面，请稍后重试。"); }
    finally { setOpening(false); }
  }

  return <>
    <button type="button" ref={button} data-update-badge title={`发现新版本 ${release.version}`}
      aria-label={`发现新版本 ${release.version}`} aria-haspopup="dialog" aria-expanded={open} aria-controls={id}
      onClick={toggle} onKeyDown={(event) => event.stopPropagation()}
      className="grid size-7 shrink-0 place-items-center rounded border border-sky-400/30 bg-sky-500/10 text-sky-300 hover:bg-sky-500/20 focus-visible:outline-2 focus-visible:outline-sky-300">
      <ArrowUpCircle size={15} aria-hidden="true" />
    </button>
    <div {...{ popover: "auto" }} ref={popover} id={id} role="dialog" aria-labelledby={`${id}-title`}
      data-update-popover tabIndex={-1} onKeyDown={(event) => event.stopPropagation()}
      className="fixed bottom-auto left-auto m-0 max-h-[min(24rem,calc(100vh-6rem))] w-[min(19rem,calc(100vw-7rem))] space-y-3 overflow-y-auto rounded-lg border border-sky-400/30 bg-[#202024] p-3 text-xs text-zinc-100 shadow-xl outline-none">
      <header className="flex items-center justify-between gap-2">
        <h2 id={`${id}-title`} className="text-sm font-semibold text-sky-200">发现新版本</h2>
        <button type="button" aria-label="关闭更新提示" className="rounded p-1 hover:bg-white/10"
          onClick={() => { popover.current?.hidePopover(); button.current?.focus(); }}><X size={14} aria-hidden="true" /></button>
      </header>
      <UpdateReleaseDetails currentVersion={currentVersion} release={release} />
      {error && <p role="alert" className="text-red-300">{error}</p>}
      <div className="flex flex-wrap items-center gap-2">
        <button type="button" data-update-download className={updatePrimary} disabled={opening} onClick={() => void download()}>前往下载</button>
        <button type="button" data-update-ignore className={updateSecondary} disabled={busy}
          onClick={() => { setError(""); void ignore().catch(() => setError("无法忽略此版本，请重试。")); }}>忽略此版本</button>
      </div>
    </div>
  </>;
}
