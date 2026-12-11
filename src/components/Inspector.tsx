// 职责：切换空态、单选规格与多选检查器，处理显式文件操作。
// 输入：当前选择、详情刷新标记、标签摘要、焦点与持久化回调。
// 输出：可滚动规格及编辑区、库筛选交互与文件定位／复制／打开动作。
import { lazy, Suspense, useState, type KeyboardEvent } from "react";
import { Copy, ExternalLink, File, Film, FolderOpen, Image, Info, Music, Pencil } from "lucide-react";
import { revealAsset } from "../api/ipc";
import { AssetAiCard } from "../ai/AssetAiCard";
import { useInspectorTags } from "../ai/useInspectorTags";
import { useAssetDetail } from "../hooks/useAssetDetail";
import { labToHex } from "../lib/labColor";
import { supportsCopyrightBadge } from "../lib/copyrightStatus";
import type { CopyrightStatus } from "../types/generated/CopyrightStatus";
import { InspectorCopyrightStatus } from "./InspectorCopyrightStatus";
import { displayPath, thumbUrl } from "../lib/media";
import { notify } from "../lib/notice";
import type { ScopeReader } from "../lib/workspaceTabs";
import { openExternal } from "../preview/helpers";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { LabColor } from "../types/generated/LabColor";
import type { NoteSaveResult } from "../types/generated/NoteSaveResult";
import type { TagSummary } from "../types/generated/TagSummary";
import { AssetNameEditor } from "./AssetNameEditor";
import { useAssetRenameContext } from "../hooks/useAssetRename";
import { BatchInspector } from "./BatchInspector";
import { InspectorSpecsCard } from "./InspectorSpecsCard";
import { NoteEditor } from "./NoteEditor";
import { RatingStars } from "./RatingStars";
import { TagEditor } from "./TagEditor";

const InspectorRightsCard = lazy(() => import("./InspectorRightsCard").then((module) => ({ default: module.InspectorRightsCard })));
const ICONS = { image: Image, video: Film, audio: Music, other: File };
// Outline recipe; hover/press only react while enabled.
const ACTION_STYLE = "flex h-7 min-w-fit flex-1 items-center justify-center gap-1.5 whitespace-nowrap rounded-ctl border border-line-strong bg-white/[0.03] px-2 text-[11px] text-zinc-300 enabled:hover:border-line-hover enabled:hover:bg-white/[0.06] enabled:hover:text-zinc-100 enabled:active:scale-[.97] disabled:cursor-not-allowed disabled:opacity-40";
const OPEN_STYLE = "flex h-8 w-full items-center justify-center gap-1.5 rounded-ctl border border-sky-400/25 bg-accent-soft text-[12px] font-medium text-sky-100 shadow-[inset_0_1px_0_rgb(255_255_255/0.06)] enabled:hover:border-sky-400/45 enabled:hover:bg-sky-500/25 enabled:active:scale-[.98] disabled:cursor-not-allowed disabled:opacity-40";
const GROUP = "mt-3 space-y-2.5 border-t border-line pt-3";
const LABEL = "text-[11px] font-medium tracking-wide text-fg-faint";

interface Props {
  card: AssetCardView | null;
  thumbsRoot: string | null;
  selectedIds: string[];
  tags: TagSummary[];
  reloadToken: number;
  scopeEpoch: number;
  readScope: ScopeReader;
  noteFocus: { id: string } | null;
  onCancelMulti: () => void;
  onColor: (color: LabColor) => void;
  onRate: (ids: readonly string[], rating: number) => Promise<void>;
  onSetCopyright: (ids: readonly string[], status: CopyrightStatus | null) => Promise<void>;
  savingCopyright: boolean;
  onNoteSaved: (id: string, result: NoteSaveResult) => void;
  onTagsChanged: () => void;
}

type SingleProps = Omit<Props, "card" | "selectedIds" | "onCancelMulti"> & { card: AssetCardView };

export function Inspector({ card, selectedIds, onCancelMulti, ...rest }: Props) {
  return (
    <aside
      data-testid="inspector"
      aria-label="检查器"
      className="flex h-full w-56 shrink-0 animate-fade-in flex-col border-l border-line bg-ink-1 min-[1100px]:w-64"
    >
      <h2 className="flex h-9 shrink-0 items-center border-b border-line px-3 text-[12px] font-medium text-zinc-300">检查器</h2>
      {selectedIds.length >= 2 ? (
        <BatchInspector ids={selectedIds} tags={rest.tags} onRate={rest.onRate} onCancel={onCancelMulti} onChanged={rest.onTagsChanged} />
      ) : card ? <SingleInspector key={card.asset_id} card={card} {...rest} /> : <EmptyInspector />}
    </aside>
  );
}

function EmptyInspector() {
  return (
    <div className="flex flex-1 animate-rise-in flex-col items-center justify-center gap-1 px-4 pb-8 text-center">
      <span className="mb-2 grid size-11 place-items-center rounded-full bg-white/[0.03] ring-1 ring-line">
        <Info size={18} strokeWidth={1.5} className="text-fg-faint" aria-hidden="true" />
      </span>
      <p className="text-[12px] text-fg-muted">选择素材以查看详情</p>
      <span className="text-[11px] text-fg-faint">悬停预览 · 空格快速查看</span>
    </div>
  );
}

function SingleInspector({ card, thumbsRoot, tags, reloadToken, scopeEpoch, readScope, noteFocus, onColor, onRate,
  onSetCopyright, savingCopyright, onNoteSaved, onTagsChanged }: SingleProps) {
  const result = useAssetDetail(card.asset_id, reloadToken, scopeEpoch, readScope);
  const detail = result?.detail;
  const tagEditor = useInspectorTags(card.asset_id, detail?.tags, scopeEpoch, readScope, onTagsChanged);
  const path = detail?.abs_path ? displayPath(detail.abs_path) : null;
  const url = thumbUrl(thumbsRoot, card);
  const fileName = card.file_name || "（未命名）";
  const kind = card.media_type ?? "other";
  const rename = useAssetRenameContext();
  const editing = rename?.session?.assetId === card.asset_id && rename.session.place === "inspector";
  if (result?.missing) return <EmptyInspector />;
  return (
    <>
      {/* Sole scroller of the aside; opacity-only entrance keeps smoke geometry stable. */}
      <div className="min-h-0 flex-1 animate-fade-in overflow-y-auto px-3 pb-4 pt-3">
        <Cover key={url ?? card.asset_id} url={url} kind={kind} />
        <div className="mt-2.5">
          {editing ? <AssetNameEditor id={card.asset_id} place="inspector" /> : (
            <h3 className="text-[13px] font-medium leading-snug text-fg">
              <button type="button" data-testid="inspector-filename" disabled={!card.file_name}
                title={card.file_name ? "点击重命名" : fileName}
                onClick={() => rename?.start(card, "inspector")} className="group flex w-full items-center gap-1.5 rounded-[4px] text-left">
                <span className="min-w-0 truncate">{fileName}</span>
                <Pencil size={12} aria-hidden="true" className="shrink-0 text-fg-faint opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100 group-disabled:!opacity-0" />
              </button>
            </h3>
          )}
        </div>
        <PathActions id={card.asset_id} path={path} />
        <div className={GROUP}>
          <div className="flex items-center justify-between gap-2">
            <span className={LABEL}>星级</span>
            <RatingStars rating={card.rating} onRate={(rating) => void onRate([card.asset_id], rating)} />
          </div>
          {supportsCopyrightBadge(card.media_type) && <InspectorCopyrightStatus id={card.asset_id}
            status={card.copyright_status} manual={card.copyright_status_manual} source={card.copyright_source} saving={savingCopyright} onSet={onSetCopyright} />}
        </div>
        {detail ? (
          <>
            <div className={GROUP}>
              <NoteEditor id={card.asset_id} initial={detail.note_body} initialUpdatedAt={detail.note_updated_at}
                focusRequest={noteFocus} onSaved={onNoteSaved} />
            </div>
            <div className={GROUP}>
              <TagEditor tags={tags} current={tagEditor.tags} busy={tagEditor.busy} failure={tagEditor.failure} onEdit={tagEditor.edit} />
            </div>
            <div className="mt-3 flex items-center justify-between gap-2 border-t border-line pt-3">
              <span className={LABEL}>主色</span>
              <div className="flex flex-wrap items-center justify-end gap-1.5">
                {!detail.colors.length && <span className="text-[11px] text-fg-faint">—</span>}
                {detail.colors.slice(0, 5).map((color, i) => (
                  <button key={i} type="button" aria-label={`筛选相似颜色 ${i + 1}`} title="点击筛选相似颜色"
                    style={{ background: labToHex(color) }} onClick={() => onColor(color)}
                    className="size-[18px] rounded-full shadow-[0_1px_2px_rgb(0_0_0/0.45)] ring-1 ring-white/15 transition-[scale,box-shadow] duration-200 ease-spring hover:scale-125 hover:ring-white/60 active:scale-95" />
                ))}
              </div>
            </div>
          </>
        ) : <p className="mt-3 border-t border-line pt-3 text-[11px] text-fg-faint">{result?.error ? "备注和标签暂不可用" : "正在读取备注和标签…"}</p>}
        <InspectorSpecsCard card={card} indexedSize={detail?.size_bytes ?? null} indexedCodec={detail?.video_codec ?? null} reloadToken={reloadToken} scopeEpoch={scopeEpoch} readScope={readScope} />
        <AssetAiCard id={card.asset_id} scopeEpoch={scopeEpoch} readScope={readScope} reloadToken={reloadToken}
          tags={tagEditor.tags} canAdopt={!!detail && !tagEditor.busy} onAdopt={(word) => tagEditor.edit([word], [])} />
        <Suspense fallback={<p className="mt-3 border-t border-line pt-3 text-[11px] text-fg-faint">正在读取版权与来源…</p>}>
          <InspectorRightsCard id={card.asset_id} fileName={card.file_name ?? ""} scopeEpoch={scopeEpoch} readScope={readScope} />
        </Suspense>
      </div>
      <footer className="shrink-0 border-t border-line bg-ink-1 p-2.5">
        <button type="button" data-testid="open-in-system" disabled={!path || kind === "other"}
          onClick={() => openExternal(card.asset_id)} onKeyDown={retainSpace} className={OPEN_STYLE}>
          <ExternalLink size={13} aria-hidden="true" /> 系统默认打开
        </button>
      </footer>
    </>
  );
}

function PathActions({ id, path }: { id: string; path: string | null }) {
  async function copyPath() {
    if (!path) return;
    try {
      await navigator.clipboard.writeText(path);
      notify("已复制路径");
    } catch {
      notify("无法复制路径", "error");
    }
  }
  return (
    <div className="mt-2.5 flex flex-wrap gap-1.5">
      <button type="button" data-testid="reveal-in-explorer" disabled={!path}
        onClick={() => void revealAsset(id).catch(() => notify("无法在文件夹中打开素材", "error"))}
        onKeyDown={retainSpace} className={ACTION_STYLE}>
        <FolderOpen size={12} aria-hidden="true" /> 文件夹中打开
      </button>
      <button type="button" data-testid="copy-file-path" title={path ?? undefined} disabled={!path}
        onClick={() => void copyPath()} onKeyDown={retainSpace} className={ACTION_STYLE}>
        <Copy size={12} aria-hidden="true" /> 复制路径
      </button>
    </div>
  );
}

function retainSpace(event: KeyboardEvent<HTMLButtonElement>) {
  // Keep keyboard activation local instead of opening the global Space QuickLook.
  if (event.code === "Space" || event.key === " ") event.stopPropagation();
}

function Cover({ url, kind }: { url: string | null; kind: keyof typeof ICONS }) {
  const [broken, setBroken] = useState(false);
  const Icon = ICONS[kind];
  return (
    <div data-testid="inspector-cover" className="relative grid aspect-video place-items-center overflow-hidden rounded-card bg-ink-0 bg-[radial-gradient(ellipse_at_center,rgb(255_255_255/0.035),transparent_72%)] ring-1 ring-white/[0.07]">
      {url && !broken ? (
        <img src={url} alt={kind === "audio" ? "音频波形" : ""} decoding="async" draggable={false}
          onError={() => setBroken(true)} className="absolute inset-0 h-full w-full animate-fade-in object-contain" />
      ) : <Icon size={24} strokeWidth={1.4} className="text-zinc-600" aria-hidden="true" />}
    </div>
  );
}
