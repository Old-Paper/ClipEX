// 职责：呈现不覆盖原生素材网的嗅探结果抽屉。
// 输入：当前页面、下载状态、已确认的库内目标和缩略图标识。
// 输出：类型筛选、复选、批量保存、清空及逐行状态。
import { useLayoutEffect, useRef, useState } from "react";
import { Download, Trash2, X } from "lucide-react";
import type { PortalDestination } from "../../types/generated/PortalDestination";
import type { SnifferKind } from "../../types/generated/SnifferKind";
import type { SnifferPage } from "../../types/generated/SnifferPage";
import { SnifferThumbnail } from "./SnifferThumbnail";
import { canQueueDownload, type SnifferDownloadState, type SnifferState } from "./useSniffer";

const KINDS = { image: "图片", video: "视频", audio: "音频" } satisfies Record<SnifferKind, string>;
const FILTERS = ["all", "image", "video", "audio"] as const;
const STATUS = { queued: "排队中", downloading: "下载中", saved: "已保存", duplicate: "已在库中", failed: "下载失败" };
const BUTTON = "inline-flex items-center justify-center gap-1 rounded px-2 py-1 hover:bg-white/10 disabled:opacity-40";
const FORMATS = new Set("avif bmp gif jpeg jpg png webp m3u8 mp4 m4v mov webm mkv aac flac m4a mp3 ogg opus wav".split(" "));

function FormatBadge({ name }: { name: string }) {
  const ext = /\.([a-z0-9]+)$/i.exec(name)?.[1].toLowerCase();
  if (!ext || !FORMATS.has(ext)) return null;
  return <span className="shrink-0 rounded border border-white/10 px-1 text-[10px] text-zinc-400">
    {ext === "m3u8" ? "HLS" : ext.toUpperCase()}
  </span>;
}

type Target = {
  destination: PortalDestination | null;
  targetName: string;
  targetError: string | null;
};

export function SnifferDrawer({ state, page, destination, targetName, targetError, close }: Target & {
  state: SnifferState;
  page: SnifferPage | null;
  close: () => void;
}) {
  return (
    <aside data-portal-sniffer-drawer aria-label="素材嗅探"
      className="flex min-h-0 w-[min(340px,48%)] shrink-0 flex-col border-l border-white/10 bg-[#1d1d22] text-xs">
      <header className="flex min-w-0 items-center justify-between gap-1 border-b border-white/10 px-2.5 py-2">
        <h2 className="truncate font-medium">素材嗅探 <span className="text-emerald-300">{page?.items.length ?? 0}</span></h2>
        <button type="button" aria-label="关闭嗅探抽屉" title="关闭嗅探抽屉" onClick={close} className={`${BUTTON} px-1.5 text-zinc-400`}>
          <X size={14} aria-hidden="true" />
        </button>
      </header>
      {(state.error ?? targetError) && <p role="alert" className="break-words px-2.5 py-2 text-red-200">{state.error ?? targetError}</p>}
      {page ? <SnifferResults key={`${page.tab_id}:${page.epoch}`} page={page} state={state} destination={destination} targetName={targetName} />
        : <p className="p-2.5 text-zinc-400">暂无活动页面。</p>}
    </aside>
  );
}

function SnifferResults({ page, state, destination, targetName }: {
  page: SnifferPage;
  state: SnifferState;
  destination: PortalDestination | null;
  targetName: string;
}) {
  const [filter, setFilter] = useState<(typeof FILTERS)[number]>("all");
  const [picked, setPicked] = useState<ReadonlySet<string>>(() => new Set());
  const selectAll = useRef<HTMLInputElement>(null);
  const visible = page.items.filter((item) => filter === "all" || item.kind === filter);
  const primary = page.items.find((item) => item.key === page.primary_key);
  const soundSite = /^https:\/\/(?:www\.)?myinstants\.com(?::443)?\//i.test(page.page);
  const eligible = (key: string) => canQueueDownload(state.downloads.get(key));
  const visibleKeys = visible.map(({ key }) => key).filter(eligible);
  const selected = page.items.map(({ key }) => key).filter((key) => picked.has(key) && eligible(key));
  const selectedVisible = visibleKeys.filter((key) => picked.has(key)).length;
  const allVisible = visibleKeys.length > 0 && selectedVisible === visibleKeys.length;
  const primaryStatus = primary && state.downloads.get(primary.key);
  const primaryNote = !destination ? "请先确认保存目录。" : !primary
    ? soundSite ? "当前没有可保存的音效，请先试听。" : "当前页没有识别到主素材。" : undefined;

  useLayoutEffect(() => {
    if (selectAll.current) selectAll.current.indeterminate = selectedVisible > 0 && !allVisible;
  }, [selectedVisible, allVisible]);

  function toggle(keys: string[], checked: boolean) {
    setPicked((old) => {
      const next = new Set(old);
      keys.forEach((key) => { if (checked) next.add(key); else next.delete(key); });
      return next;
    });
  }

  function startDownload() {
    if (!destination || state.clearing || !selected.length) return;
    state.enqueue(page.epoch, selected, destination);
    toggle(selected, false);
  }

  return (
    <>
      <div className="grid gap-1 border-b border-white/10 px-2.5 py-2">
        <button type="button" data-portal-sniffer-primary title={primaryNote ?? primary?.name}
          disabled={!destination || !primary || state.clearing || !canQueueDownload(primaryStatus)}
          onClick={() => { if (destination && primary) state.enqueue(page.epoch, [primary.key], destination, true); }}
          className={`${BUTTON} bg-emerald-900/70 text-emerald-100`}>
          <Download size={14} aria-hidden="true" />{soundSite ? "保存当前音效" : "直接下载主素材"}
        </button>
        {primaryNote && <p className="text-zinc-400">{primaryNote}</p>}
        <RowStatus status={primaryStatus} />
      </div>
      <div className="flex flex-wrap items-center gap-1 border-b border-white/10 p-2">
        <div className="flex flex-wrap gap-1" role="group" aria-label="素材类型筛选">
          {FILTERS.map((kind) => (
            <button key={kind} type="button" data-portal-sniffer-filter={kind} aria-pressed={filter === kind}
              onClick={() => setFilter(kind)} className={`${BUTTON} aria-pressed:bg-emerald-900/70 aria-pressed:text-emerald-100`}>
              {kind === "all" ? "全部" : KINDS[kind]}
            </button>
          ))}
        </div>
        <button type="button" data-portal-sniffer-clear aria-label="清空嗅探结果" title="清空嗅探结果"
          disabled={state.clearing || page.items.length === 0} onClick={() => { setPicked(new Set()); state.clear(page.epoch); }}
          className={`${BUTTON} ml-auto text-zinc-400`}><Trash2 size={14} aria-hidden="true" /></button>
      </div>
      <label className="flex items-center gap-1.5 px-2.5 py-2 text-zinc-300">
        <input ref={selectAll} type="checkbox" data-portal-sniffer-select-all checked={allVisible} disabled={state.clearing || !visibleKeys.length}
          onChange={(event) => toggle(visibleKeys, event.currentTarget.checked)} className="accent-emerald-500" />全选当前筛选
      </label>
      <ul className="min-h-0 flex-1 space-y-1.5 overflow-auto px-2 pb-2">
        {!visible.length && <li className="px-1 py-2 text-zinc-400">{page.items.length ? "没有此类型的素材。" : "当前页面暂无嗅探结果。"}</li>}
        {visible.map((item) => (
          <li key={item.key} data-portal-sniffer-row data-kind={item.kind} className="flex min-w-0 items-center gap-2 rounded border border-white/10 p-1.5">
            <input type="checkbox" aria-label={`选择 ${item.name}`} checked={picked.has(item.key) && eligible(item.key)}
              disabled={state.clearing || !eligible(item.key)} onChange={(event) => toggle([item.key], event.currentTarget.checked)}
              className="shrink-0 accent-emerald-500" />
            <SnifferThumbnail tabId={page.tab_id} epoch={page.epoch} item={item} />
            <div className="min-w-0 flex-1">
              <p className="truncate text-zinc-100" title={item.name}>{item.name}</p>
              <p className="truncate text-zinc-400" title={item.label}>{KINDS[item.kind]}{item.label ? ` · ${item.label}` : ""}</p>
              <RowStatus status={state.downloads.get(item.key)} />
            </div>
            <FormatBadge name={item.name} />
          </li>
        ))}
      </ul>
      <footer className="grid gap-1.5 border-t border-white/10 p-2.5">
        <p className="truncate text-zinc-400" title={targetName}>{targetName}</p>
        <button type="button" data-portal-sniffer-download disabled={!destination || !selected.length || state.clearing}
          className={`${BUTTON} bg-emerald-800 py-1.5 text-emerald-50 hover:bg-emerald-700`} onClick={startDownload}>
          <Download size={14} aria-hidden="true" />下载选中{selected.length ? ` (${selected.length})` : ""}
        </button>
      </footer>
    </>
  );
}

function RowStatus({ status }: { status?: SnifferDownloadState }) {
  if (!status) return null;
  const error = status.phase === "failed" ? status.error : null;
  return <p role="status" data-portal-sniffer-status={status.phase} title={error ?? undefined}
    className={`truncate ${error ? "text-red-200" : "text-emerald-300"}`}>{STATUS[status.phase]}{error ? `：${error}` : ""}</p>;
}
