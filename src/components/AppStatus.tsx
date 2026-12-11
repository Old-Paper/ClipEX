// 职责：承载工具栏的独立轮询和全局短消息。
// 输入：工具栏属性、设置状态、守护与同步服务。
// 输出：工具栏、对应对话框及通知。
import { lazy, Suspense, useEffect, useState, type ComponentProps } from "react";
import { Command, X } from "lucide-react";
import { Toolbar } from "./Toolbar";
import type { SettingsTab } from "./SettingsModal";
import { ShortcutSheet } from "./ShortcutSheet";
import { LazyCommandPalette } from "./AppLazy";
import type { CommandPaletteProps } from "./CommandPalette";
import { useGuard } from "../hooks/useGuard";
import { useSync } from "../hooks/useSync";
import { hasBlockingPanel } from "../lib/folderSidebar";
import { hasTypingFocus } from "../lib/hotkeyProtection";
import { dismissNotice, useNotice } from "../lib/notice";
import { getPreview } from "../preview/store";
import { UpdateProvider } from "../update/UpdateProvider";

const SettingsModal = lazy(() => import("./SettingsModal").then((m) => ({ default: m.SettingsModal })));
const SyncTrashGuardModal = lazy(() => import("./SyncTrashGuardModal").then((m) => ({ default: m.SyncTrashGuardModal })));

export function GuardedToolbar({ settingsTab, onCloseSettings, onOpenSettings, onReopenOnboarding, ...props }: Omit<ComponentProps<typeof Toolbar>, "guard" | "sync" | "syncError" | "syncProgress" | "onOpenSettings" | "onOpenAiSettings" | "onOpenSync"> & {
  settingsTab: SettingsTab | null;
  onOpenSettings: (tab: SettingsTab) => void;
  onCloseSettings: () => void;
  onReopenOnboarding: () => void;
}) {
  // Polling updates the toolbar and dialog without re-rendering the asset grid.
  const guard = useGuard();
  const sync = useSync(props.lib.refreshLibrary);
  return (
    <UpdateProvider>
      <Toolbar {...props} guard={guard} sync={sync.status} syncError={sync.statusError} syncProgress={sync.progress}
        onOpenSettings={() => onOpenSettings("performance")} onOpenAiSettings={() => onOpenSettings("ai")}
        onOpenSync={() => onOpenSettings("sync")} />
      {settingsTab && <Suspense fallback={null}><SettingsModal status={guard} sync={sync} roots={props.lib.roots} mcpBatches={props.lib.mcpBatches}
        initialTab={settingsTab} onClose={onCloseSettings} onReopenOnboarding={onReopenOnboarding} /></Suspense>}
      {sync.trashModalOpen && <Suspense fallback={null}><SyncTrashGuardModal onClose={sync.dismissTrashModal} /></Suspense>}
    </UpdateProvider>
  );
}

export function ExternalDropNotice({ hint }: { hint: string }) {
  return <div className="pointer-events-none fixed inset-1.5 z-[95] animate-fade-in rounded-[10px] border-2 border-dashed border-sky-400/60 bg-sky-400/[0.04] shadow-[inset_0_0_0_1px_rgb(0_0_0/.4),inset_0_0_60px_-10px_oklch(0.74_0.135_252/.25)]" data-external-drop>
    <p role="status" className="absolute inset-x-0 bottom-4 mx-auto w-fit max-w-[90vw] animate-toast-in rounded-[10px] border border-line-strong bg-ink-3 px-3.5 py-2 text-center text-[12px] text-sky-100 shadow-float">
      {hint}
    </p>
  </div>;
}

export function ExternalDropHelp() {
  return <div className="flex h-7 shrink-0 items-center gap-2 border-t border-line pl-3 pr-1.5">
    <p className="min-w-0 flex-1 truncate text-[11px] text-fg-faint" data-external-drop-help>
      仅接收本机文件或文件夹；网页和聊天附件请先保存到本机。
    </p>
    <button
      type="button"
      title="快速跳转与命令面板（Ctrl+K）"
      onClick={() => window.dispatchEvent(new CustomEvent("clipex:open-command-palette"))}
      className="flex h-5 shrink-0 items-center gap-1 rounded-[4px] px-1.5 text-[11px] text-fg-faint hover:bg-white/[0.06] hover:text-zinc-200"
    >
      <Command size={11} aria-hidden="true" />Ctrl+K
    </button>
    <ShortcutSheet />
  </div>;
}

export function CommandPaletteHost(props: Omit<CommandPaletteProps, "onClose"> & { disabled?: boolean }) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const onOpen = () => { if (!props.disabled) setOpen(true); };
    const onKey = (e: KeyboardEvent) => {
      if (props.disabled || e.defaultPrevented || e.isComposing || e.repeat) return;
      if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey || e.code !== "KeyK") return;
      if (hasTypingFocus(e.target, document.activeElement) || hasBlockingPanel() || getPreview().mode === "quicklook") return;
      e.preventDefault();
      setOpen((v) => !v);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("clipex:open-command-palette", onOpen);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("clipex:open-command-palette", onOpen);
    };
  }, [props.disabled]);
  if (!open) return null;
  return <LazyCommandPalette {...props} onClose={() => setOpen(false)} />;
}

const NOTICE_TONE = {
  error: "text-red-100 [--notice-dot:var(--color-red-400)]",
  success: "text-emerald-50 [--notice-dot:var(--color-emerald-400)]",
  info: "text-zinc-100 [--notice-dot:var(--color-sky-400)]",
} as const;

export function NoticeBar({ inline }: { inline: boolean }) {
  const notice = useNotice();
  if (!notice) return null;
  return (
    <div
      key={notice.id}
      role="status"
      className={`${inline ? "relative mx-auto my-1.5 w-fit shrink-0 justify-center" : "fixed inset-x-0 bottom-4 z-[90] mx-auto w-fit max-w-[70vw]"} flex animate-toast-in items-center gap-2.5 rounded-[10px] border border-line-strong bg-ink-3 py-2 pl-3 pr-2 text-[12px] shadow-float ${NOTICE_TONE[notice.tone]}`}
    >
      <span aria-hidden="true" className="size-1.5 shrink-0 rounded-full bg-[var(--notice-dot)] shadow-[0_0_0_3px_color-mix(in_oklab,var(--notice-dot)_22%,transparent)]" />
      <span className="break-all">{notice.text}</span>
      <button type="button" aria-label="关闭提示" onClick={dismissNotice} className="grid size-5 shrink-0 place-items-center rounded-[5px] text-fg-muted hover:bg-white/10 hover:text-zinc-100">
        <X size={13} />
      </button>
    </div>
  );
}
