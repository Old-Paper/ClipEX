// 职责：承载工具栏的独立轮询和全局短消息。
// 输入：工具栏属性、设置状态、守护与同步服务。
// 输出：工具栏、对应对话框及通知。
import type { ComponentProps } from "react";
import { X } from "lucide-react";
import { Toolbar } from "./Toolbar";
import { SettingsModal, type SettingsTab } from "./SettingsModal";
import { SyncTrashGuardModal } from "./SyncTrashGuardModal";
import { useGuard } from "../hooks/useGuard";
import { useSync } from "../hooks/useSync";
import { dismissNotice, useNotice } from "../lib/notice";
import { UpdateProvider } from "../update/UpdateProvider";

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
      {settingsTab && <SettingsModal status={guard} sync={sync} roots={props.lib.roots} mcpBatches={props.lib.mcpBatches}
        initialTab={settingsTab} onClose={onCloseSettings} onReopenOnboarding={onReopenOnboarding} />}
      {sync.trashModalOpen && <SyncTrashGuardModal onClose={sync.dismissTrashModal} />}
    </UpdateProvider>
  );
}

export function ExternalDropNotice({ hint }: { hint: string }) {
  return <div className="pointer-events-none fixed inset-1 z-[95] rounded-md border-2 border-sky-400/55 shadow-[inset_0_0_0_1px_#111827]" data-external-drop>
    <p role="status" className="absolute bottom-3 left-1/2 max-w-[90vw] -translate-x-1/2 rounded-md bg-[#171e26] px-3 py-2 text-center text-xs text-sky-100 ring-1 ring-sky-400/35">
      {hint}
    </p>
  </div>;
}

export function ExternalDropHelp() {
  return <p className="shrink-0 truncate px-3 py-1 text-[10px] text-zinc-400" data-external-drop-help>
    仅接收本机文件或文件夹；网页和聊天附件请先保存到本机。
  </p>;
}

export function NoticeBar({ inline }: { inline: boolean }) {
  const notice = useNotice();
  if (!notice) return null;
  return (
    <div
      role="status"
      className={`${inline ? "relative shrink-0 justify-center" : "fixed bottom-4 left-1/2 z-[90] max-w-[70vw] -translate-x-1/2 shadow-lg"} flex items-center gap-3 rounded-md px-3 py-2 text-[12px] ring-1 ${
        notice.tone === "error"
          ? "bg-[#2a1618] text-red-200 ring-red-500/30"
          : notice.tone === "success"
            ? "bg-emerald-950 text-emerald-100 ring-emerald-500/30"
            : "bg-[#202024] text-zinc-200 ring-white/10"
      }`}
    >
      <span className="break-all">{notice.text}</span>
      <button type="button" aria-label="关闭提示" onClick={dismissNotice} className="text-zinc-500 hover:text-zinc-200">
        <X size={13} />
      </button>
    </div>
  );
}
