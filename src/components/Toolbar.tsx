// 职责：顶部工具栏提供库操作、实时搜索、缩放、状态和设置入口。
// 输入：素材库、缩略图尺寸、检查器、资源守护与同步状态。
// 输出：挂载、扫描、缩放、折叠与打开设置的回调；不直接调用 IPC。
import {
  FileInput, FolderPlus, Inbox, Layers3, Loader2, PanelRightClose, PanelRightOpen, RefreshCw, Search, Settings, X,
} from "lucide-react";
import type { MouseEventHandler, ReactNode } from "react";
import { AiQueueBadge } from "../ai/AiQueueBadge";
import { UpdateBadge } from "../update/UpdatePopover";
import { searchKey } from "../lib/searchMode";
import { AiSemanticButton, runAiSearch } from "../ai/AiSearchPanel";
import type { AiSearch } from "../ai/useAiSearch";
import type { Library, ScanFeedback } from "../hooks/useLibrary";
import type { BrowsePreferences } from "../lib/browsePreferences";
import { SortMenu } from "./SortMenu";
import { ViewOptions } from "./ViewOptions";
import { baseName } from "../lib/media";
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

export function Toolbar({ lib, semanticSearch, browsePreferences, onBrowsePreferences, thumbSize, onThumbSize, inspectorOpen, onToggleInspector, inbox, guard, sync, syncError, syncProgress, onOpenSettings, onOpenAiSettings, onOpenSync }: Props) {
  const busy = lib.scanning !== null || lib.changingRoots || lib.backfillingColors || !!lib.foregroundLock;
  const noRoots = lib.roots.length === 0;
  const inspectorLabel = inspectorOpen ? "收起检查器" : "展开检查器";

  return (
    <header className="grid h-11 shrink-0 grid-cols-[1fr_minmax(0,20rem)_1fr] items-center gap-2 border-b border-white/[0.08] bg-[#1c1c20] px-3 text-[12px]">
      <div className="flex items-center gap-1">
        <div className="mr-2 flex shrink-0 items-center gap-2 text-[14px] font-semibold tracking-wide text-zinc-100">
          <Layers3 size={17} className="text-sky-400" aria-hidden="true" /> ClipEX
        </div>
        <ToolButton
          disabled={busy}
          onClick={() => void lib.addFolder()}
          title={lib.foregroundLock ?? "添加文件夹"} label="添加文件夹"
        >
          <FolderPlus size={14} />
        </ToolButton>
        <ToolButton disabled={busy || noRoots || lib.crossSearch || !lib.activeRoot}
          title={lib.foregroundLock ?? (!lib.activeRoot || lib.crossSearch ? "先打开目标库或目录" : "选择本机文件导入当前目录（可多选）")}
          label="导入文件" testId="import-files" onClick={() => void lib.importFiles()}>
          <FileInput size={14} />
        </ToolButton>
        <span className="mx-1 h-4 w-px bg-white/[0.08]" aria-hidden="true" />
        <ToolButton
          disabled={busy || noRoots}
          onClick={(event) => void lib.scan(lib.rootId, event.ctrlKey)}
          title={lib.foregroundLock ?? "重新扫描（按住 Ctrl 点击强制全量重扫）"}
          label="重新扫描"
          testId="rescan"
        >
          <RefreshCw size={13} /> <span className="hidden whitespace-nowrap min-[1100px]:inline">重新扫描</span>
        </ToolButton>
        <button type="button" data-inbox-toggle aria-label="未分类整理" aria-expanded={inbox.open}
          disabled={!inbox.enabled} onClick={inbox.toggle}
          className="flex h-7 shrink-0 items-center gap-1 rounded px-2 text-[11px] text-zinc-300 hover:bg-white/[0.07] aria-expanded:bg-sky-950 disabled:opacity-40">
          <Inbox size={14} aria-hidden="true" /><span className="whitespace-nowrap">未分类整理</span>
          <span data-inbox-count className="tabular-nums text-sky-300">{inbox.count ?? "—"}</span>
        </button>
      </div>

      <div className="flex h-7 min-w-0 items-center gap-2 rounded border border-white/[0.07] bg-black/15 px-2.5 text-zinc-500 focus-within:border-sky-500/50">
        <Search size={13} className="shrink-0" aria-hidden="true" />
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
          className="min-w-0 flex-1 bg-transparent text-[11px] text-zinc-100 outline-none [&::-webkit-search-cancel-button]:hidden"
        />
        {lib.searchDraft && (
          <button type="button" aria-label="清空搜索" onClick={lib.clearSearch} className="rounded p-0.5 hover:text-zinc-100">
            <X size={13} />
          </button>
        )}
        {lib.roots.length >= 2 && (
          <button type="button" data-workspace-cross-search aria-pressed={lib.crossSearch}
            title="在所有已挂载的素材库中搜索" onClick={() => lib.setCrossSearch(!lib.crossSearch)}
            className={`shrink-0 whitespace-nowrap rounded px-1.5 py-0.5 ${lib.crossSearch ? "bg-sky-950 text-sky-200" : "text-zinc-400 hover:bg-white/10"}`}>
            全部库
          </button>
        )}
        <AiSemanticButton search={semanticSearch} onOpenAiSettings={onOpenAiSettings} />
      </div>

      <div className="flex items-center justify-self-end gap-2">
        <SortMenu sort={browsePreferences.sort} onChange={(sort) => onBrowsePreferences({ ...browsePreferences, sort, sortExplicit: true })} />
        <ViewOptions preferences={browsePreferences} onChange={onBrowsePreferences} />
        <label className={`${browsePreferences.layout === "list" ? "hidden" : "flex"} items-center gap-2 text-[11px] text-zinc-400`} title={`缩略图尺寸：${thumbSize} px`}>
          <span className="hidden min-[1100px]:inline">缩放</span>
          <input
            type="range"
            min={120}
            max={360}
            step={1}
            value={thumbSize}
            onChange={(e) => onThumbSize(Number(e.target.value))}
            className="h-1 w-14 accent-sky-500 min-[1100px]:w-24"
            aria-label="缩略图尺寸"
          />
        </label>
        <VolumeSpeakerControl placement="toolbar" className="grid size-7 place-items-center rounded text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100" />
        <ScanStatus lib={lib} />
        <GuardBadge status={guard} />
        <AiQueueBadge root={lib.activeRoot} roots={lib.roots} scopeEpoch={lib.scopeEpoch} readScope={lib.readScope} />
        <SyncStatusBadge status={sync} progress={syncProgress} error={syncError} onOpen={onOpenSync} />
        <UpdateBadge />
        <button
          type="button"
          onClick={onOpenSettings}
          title="设置"
          aria-label="设置"
          aria-haspopup="dialog"
          data-testid="open-settings"
          className="grid h-7 w-7 shrink-0 place-items-center rounded text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100"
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
          className="grid h-7 w-7 shrink-0 place-items-center rounded text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100"
        >
          {inspectorOpen ? <PanelRightClose size={15} /> : <PanelRightOpen size={15} />}
        </button>
      </div>
    </header>
  );
}

function ScanStatus({ lib }: { lib: Library }) {
  const rootId = lib.scanning ?? lib.rootId ?? lib.lastScanRootId;
  const root = lib.roots.find((r) => r.root_id === rootId);
  const running = lib.scanning !== null;
  const visibleRoots = lib.rootId === null && !running ? lib.roots : root ? [root] : [];
  const completed = visibleRoots.flatMap((item) => {
    const feedback = lib.feedback[item.root_id];
    return feedback ? [{ name: baseName(item.display_path), feedback }] : [];
  });
  const failed = !running && (!!lib.healthError || completed.some(({ feedback }) => !!feedback.error));
  const partial = completed.some(({ feedback }) => feedback.summary?.complete === false);
  const ready = completed.length > 0 || !!lib.health;
  const label = running ? "扫描中" : lib.healthError ? "库异常" : failed ? "扫描失败" : partial
    ? "扫描未完整" : completed.length ? "扫描完成" : ready ? "就绪" : "检查中";
  const summaries = completed.map(({ name, feedback }) => formatScan(name, feedback));
  const health = lib.healthError ? `数据库异常：${lib.healthError}` : lib.health
    ? `库正常 · SQLite ${lib.health.sqlite_version} · v${lib.health.user_version} · ${lib.health.journal_mode.toUpperCase()}`
    : "检查数据库…";
  const title = [
    running && root ? `正在扫描：${baseName(root.display_path)}` : label,
    ...summaries,
    health,
  ].join("\n");

  return (
    <span
      role="status"
      title={title}
      data-testid="scan-summary"
      className="inline-flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded border border-white/[0.07] px-2 text-[10.5px] text-zinc-400"
    >
      {running ? <Loader2 size={11} className="animate-spin text-sky-400" /> : (
        <span className={`h-1.5 w-1.5 rounded-full ${failed ? "bg-red-400" : partial ? "bg-amber-400" : ready ? "bg-emerald-400" : "bg-zinc-500"}`} />
      )}
      {label}
      <span className="sr-only" data-testid="health">{health}</span>
    </span>
  );
}

function formatScan(name: string, feedback: ScanFeedback) {
  const elapsed = `耗时 ${(feedback.elapsedMs / 1000).toFixed(2)} 秒`;
  const s = feedback.summary;
  if (!s) return `${name}：扫描失败 · ${feedback.error ?? "未知原因"} · ${elapsed}`;
  const parts = [`已见 ${s.files_seen}`, `入库 ${s.indexed}`, `未变 ${s.unchanged}`, `重绑 ${s.rebound}`, elapsed];
  if (s.marked_missing) parts.push(`缺失 ${s.marked_missing}`);
  if (s.removed_ignored) parts.push(`清理已忽略的索引 ${s.removed_ignored} 条`);
  if (s.thumbs_pending) parts.push(`封面待生成 ${s.thumbs_pending}`);
  if (s.thumbs_failed) parts.push(`封面失败 ${s.thumbs_failed}`);
  if (!s.complete) parts.push("未完整");
  if (!s.ffmpeg_available) parts.push("未检测到 FFmpeg");
  return `${name}：${feedback.forced ? "强制重扫" : "增量扫描"} · ${parts.join(" · ")}`;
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
      className="inline-flex h-7 shrink-0 items-center gap-1.5 rounded px-2 text-[11px] text-zinc-300 hover:bg-white/[0.07] disabled:cursor-not-allowed disabled:opacity-40"
    >
      {props.children}
    </button>
  );
}
