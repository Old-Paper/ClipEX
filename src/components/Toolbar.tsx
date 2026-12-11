// 职责：顶部命令栏提供库操作、实时搜索、缩放、状态和设置入口。
// 输入：素材库、缩略图尺寸、检查器、资源守护与同步状态。
// 输出：挂载、扫描、缩放、折叠与打开设置的回调；不直接调用 IPC。
import {
  FileInput, FolderPlus, Inbox, PanelRightClose, PanelRightOpen, RefreshCw, Search, Settings, X,
} from "lucide-react";
import { useRef, type CSSProperties, type MouseEventHandler, type ReactNode } from "react";
import { AiQueueBadge } from "../ai/AiQueueBadge";
import { UpdateBadge } from "../update/UpdatePopover";
import { usePanelHotkeys } from "../hooks/usePanelHotkeys";
import { searchKey } from "../lib/searchMode";
import { AiSemanticButton, runAiSearch } from "../ai/AiSearchPanel";
import type { AiSearch } from "../ai/useAiSearch";
import type { Library } from "../hooks/useLibrary";
import type { BrowsePreferences } from "../lib/browsePreferences";
import { SortMenu } from "./SortMenu";
import { ViewOptions } from "./ViewOptions";
import { ScanStatus } from "./ScanStatus";
import { VolumeSpeakerControl } from "../preview/VolumeSpeakerControl";
import type { GuardStatus } from "../types/generated/GuardStatus";
import type { SyncProgress } from "../types/generated/SyncProgress";
import type { SyncStatus } from "../types/generated/SyncStatus";
import { GuardBadge } from "./GuardStatusView";
import { SyncStatusBadge } from "./SyncStatusBadge";

interface Props {
  lib: Library;
  semanticSearch: AiSearch["semantic"];
  browsePreferences: BrowsePreferences;
  onBrowsePreferences: (value: BrowsePreferences) => void;
  thumbSize: number;
  onThumbSize: (value: number) => void;
  inspectorOpen: boolean;
  onToggleInspector: () => void;
  inbox: { count: number | null; open: boolean; enabled: boolean; toggle: () => void };
  guard: GuardStatus | null;
  sync: SyncStatus | null;
  syncError: string;
  syncProgress: SyncProgress | null;
  onOpenSettings: () => void;
  onOpenAiSettings: () => void;
  onOpenSync: () => void;
}

const ICON_BUTTON = "grid size-7 shrink-0 place-items-center rounded-ctl text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94]";
const THUMB_MIN = 120;
const THUMB_MAX = 360;

export function Toolbar({ lib, semanticSearch, browsePreferences, onBrowsePreferences, thumbSize, onThumbSize, inspectorOpen, onToggleInspector, inbox, guard, sync, syncError, syncProgress, onOpenSettings, onOpenAiSettings, onOpenSync }: Props) {
  const busy = lib.scanning !== null || lib.changingRoots || lib.backfillingColors || !!lib.foregroundLock;
  const noRoots = lib.roots.length === 0;
  const inspectorLabel = inspectorOpen ? "收起检查器" : "展开检查器";
  const fill = `${((thumbSize - THUMB_MIN) / (THUMB_MAX - THUMB_MIN)) * 100}%`;
  const header = useRef<HTMLElement>(null);
  usePanelHotkeys({ header, preferences: browsePreferences, onPreferences: onBrowsePreferences, thumbSize, onThumbSize, inspectorOpen, onToggleInspector });

  return (
    <header ref={header} className="grid h-11 shrink-0 grid-cols-[auto_minmax(11rem,1fr)_auto] items-center gap-3 border-b border-line bg-ink-1 px-2.5 text-[12px]">
      <div className="flex items-center gap-0.5">
        <ToolButton
          disabled={busy}
          onClick={() => void lib.addFolder()}
          title={lib.foregroundLock ?? "添加文件夹"} label="添加文件夹"
        >
          <FolderPlus size={15} />
        </ToolButton>
        <ToolButton disabled={busy || noRoots || lib.crossSearch || !lib.activeRoot}
          title={lib.foregroundLock ?? (!lib.activeRoot || lib.crossSearch ? "先打开目标库或目录" : "选择本机文件导入当前目录（可多选）")}
          label="导入文件" testId="import-files" onClick={() => void lib.importFiles()}>
          <FileInput size={15} />
        </ToolButton>
        <ToolButton
          disabled={busy || noRoots}
          onClick={(event) => void lib.scan(lib.rootId, event.ctrlKey)}
          title={lib.foregroundLock ?? "重新扫描（按住 Ctrl 点击强制全量重扫）"}
          label="重新扫描"
          testId="rescan"
        >
          <RefreshCw size={14} className={lib.scanning !== null ? "animate-spin [animation-duration:1.4s]" : ""} />
          <span className="hidden whitespace-nowrap min-[1100px]:inline">重新扫描</span>
        </ToolButton>
        <span className="mx-1.5 h-4 w-px bg-line-strong" aria-hidden="true" />
        <button type="button" data-inbox-toggle aria-label="未分类整理" aria-expanded={inbox.open}
          disabled={!inbox.enabled} onClick={inbox.toggle}
          className="group flex h-7 shrink-0 items-center gap-1.5 rounded-ctl border border-transparent px-2 text-[12px] text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100 aria-expanded:border-sky-400/30 aria-expanded:bg-accent-soft aria-expanded:text-sky-100 active:scale-[.97] disabled:opacity-40">
          <Inbox size={14} aria-hidden="true" /><span className="hidden whitespace-nowrap min-[1100px]:inline">未分类整理</span>
          <span data-inbox-count className="min-w-5 rounded-full bg-white/[0.07] px-1.5 text-center text-[11px] leading-[18px] tabular-nums text-sky-200 group-aria-expanded:bg-sky-400/20">{inbox.count ?? "—"}</span>
        </button>
      </div>

      <div className="group/search flex h-8 min-w-0 items-center gap-2 rounded-ctl border border-line-strong bg-ink-0 pl-2.5 pr-1 text-fg-faint transition-[border-color,box-shadow] duration-200 ease-out-quint hover:border-line-hover focus-within:border-sky-400/60 focus-within:shadow-[0_0_0_3px_var(--color-accent-soft)]">
        <Search size={14} className="shrink-0 transition-colors group-focus-within/search:text-sky-300" aria-hidden="true" />
        <input
          type="search" data-library-search
          value={lib.searchDraft}
          onChange={(e) => lib.setSearchDraft(e.currentTarget.value)}
          onKeyDown={(e) => {
            const action = searchKey({ key: e.key, ctrlKey: e.ctrlKey, altKey: e.altKey, metaKey: e.metaKey, isComposing: e.nativeEvent.isComposing });
            if (action) {
              e.preventDefault();
              e.stopPropagation();
              if (action === "ai") runAiSearch(semanticSearch, onOpenAiSettings);
              else semanticSearch.clearExpansion();
              return;
            }
            if (e.key !== "Escape" || e.nativeEvent.isComposing) return;
            e.preventDefault();
            e.stopPropagation();
            if (lib.searchDraft) lib.clearSearch();
            else e.currentTarget.blur();
          }}
          aria-label="搜索文件名、标签、备注和本地 AI 摘要"
          placeholder="搜索素材、备注或一句描述"
          className="min-w-0 flex-1 bg-transparent text-[12px] text-zinc-100 outline-none [&::-webkit-search-cancel-button]:hidden"
        />
        {lib.searchDraft ? (
          <button type="button" aria-label="清空搜索" onClick={lib.clearSearch}
            className="grid size-5 shrink-0 place-items-center rounded-full text-fg-muted hover:bg-white/10 hover:text-zinc-100">
            <X size={12} />
          </button>
        ) : (
          <kbd aria-hidden="true" className="hidden shrink-0 rounded-[4px] border border-line-strong px-1 font-sans text-[10px] leading-4 text-fg-faint min-[1100px]:block group-focus-within/search:opacity-0">Ctrl F</kbd>
        )}
        {lib.roots.length >= 2 && (
          <button type="button" data-workspace-cross-search aria-pressed={lib.crossSearch}
            title="在所有已挂载的素材库中搜索" onClick={() => lib.setCrossSearch(!lib.crossSearch)}
            className={`h-6 shrink-0 whitespace-nowrap rounded-[5px] px-2 text-[11px] ${lib.crossSearch ? "bg-accent-soft text-sky-100 ring-1 ring-sky-400/30" : "text-fg-muted hover:bg-white/[0.06] hover:text-zinc-200"}`}>
            全部库
          </button>
        )}
        <AiSemanticButton search={semanticSearch} onOpenAiSettings={onOpenAiSettings} />
      </div>

      <div className="flex min-w-0 items-center justify-self-end gap-1">
        <SortMenu sort={browsePreferences.sort} onChange={(sort) => onBrowsePreferences({ ...browsePreferences, sort, sortExplicit: true })} />
        <ViewOptions preferences={browsePreferences} onChange={onBrowsePreferences} />
        <label className={`${browsePreferences.layout === "list" ? "hidden" : "flex"} items-center gap-2 px-1 text-[11px] text-fg-muted`} title={`缩略图尺寸：${thumbSize} px`}>
          <span className="hidden min-[1100px]:inline">缩放</span>
          <input
            type="range"
            min={THUMB_MIN}
            max={THUMB_MAX}
            step={1}
            value={thumbSize}
            onChange={(e) => onThumbSize(Number(e.target.value))}
            style={{ "--range-fill": fill } as CSSProperties}
            className="clipex-range w-14 min-[1100px]:w-24"
            aria-label="缩略图尺寸"
          />
        </label>
        <VolumeSpeakerControl placement="toolbar" className={ICON_BUTTON} />
        <span className="mx-1 h-4 w-px bg-line-strong" aria-hidden="true" />
        <div className="flex items-center gap-1">
          <ScanStatus lib={lib} />
          <GuardBadge status={guard} />
          <AiQueueBadge root={lib.activeRoot} roots={lib.roots} scopeEpoch={lib.scopeEpoch} readScope={lib.readScope} />
          <SyncStatusBadge status={sync} progress={syncProgress} error={syncError} onOpen={onOpenSync} />
          <UpdateBadge />
        </div>
        <span className="mx-1 h-4 w-px bg-line-strong" aria-hidden="true" />
        <button
          type="button"
          onClick={onOpenSettings}
          title="设置"
          aria-label="设置"
          aria-haspopup="dialog"
          data-testid="open-settings"
          className={`${ICON_BUTTON} [&>svg]:transition-transform [&>svg]:duration-500 [&>svg]:ease-out-quint hover:[&>svg]:rotate-45`}
        >
          <Settings size={15} aria-hidden="true" />
        </button>
        <button
          type="button"
          onClick={onToggleInspector}
          title={inspectorLabel}
          aria-label={inspectorLabel}
          aria-expanded={inspectorOpen}
          data-testid="toggle-inspector"
          className={`${ICON_BUTTON} aria-expanded:text-sky-300`}
        >
          {inspectorOpen ? <PanelRightClose size={15} /> : <PanelRightOpen size={15} />}
        </button>
      </div>
    </header>
  );
}

function ToolButton(props: {
  disabled: boolean;
  onClick: MouseEventHandler<HTMLButtonElement>;
  title: string;
  label?: string;
  testId?: string;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      disabled={props.disabled}
      onClick={props.onClick}
      title={props.title}
      aria-label={props.label ?? props.title}
      data-testid={props.testId}
      className="inline-flex h-7 min-w-7 shrink-0 items-center justify-center gap-1.5 rounded-ctl px-1.5 text-[12px] text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94] disabled:cursor-not-allowed disabled:opacity-35 disabled:active:scale-100"
    >
      {props.children}
    </button>
  );
}
