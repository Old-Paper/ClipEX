// 职责：网格或列表单张卡片：静态 320px WebP 或格式占位图标，加格式/时长/备注角标与悬停蓄力条。
// 输入：AssetCardView、定位样式、缩略图缓存根、选中态与交互回调。
// 输出：纯静态 DOM（严禁 <video>/<audio>）；悬停只通知 preview engine，由其决定是否解码。
import { memo, useEffect, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { mediaPriority } from "../api/mediaEnrichment";
import { needsMediaEnrichment } from "../lib/mediaPriority";
import { File, FileAudio, FileImage, FileVideo, StickyNote } from "lucide-react";
import { searchReasonText } from "../ai/searchRules.mjs";
import { DRAG_THRESHOLD_PX, useAssetDrag } from "../hooks/useAssetDrag";
import type { BrowseLayout, CardVisibility } from "../lib/browsePreferences";
import { getDragOwner } from "../lib/dragLock";
import { formatFileSize } from "../lib/fileSize";
import { formatDuration, formatResolutionTier, MEDIA_LABEL, thumbUrl } from "../lib/media";
import { seekHoverAudio } from "../preview/AudioWaveform";
import { cancelHover, HOVER_DELAY_MS, hoverEnter, hoverLeave } from "../preview/engine";
import { endScrub, moveScrub, trackScrubOrigin } from "../preview/scrub";
import { isActiveCard, usePreview } from "../preview/store";
import type { AssetCardView } from "../types/generated/AssetCardView";

interface Props {
  card: AssetCardView;
  reasons?: readonly string[];
  x: number;
  y: number;
  width: number;
  height: number;
  thumbHeight: number;
  layout: BrowseLayout;
  lane: "browse" | "inbox";
  visibility: CardVisibility;
  thumbsRoot: string | null;
  selectedIds: ReadonlySet<string>;
  highlighted: boolean;
  onSelect: (card: AssetCardView, modifiers: { ctrlKey: boolean; shiftKey: boolean }) => void;
  onOpen: (card: AssetCardView) => void;
  onMenu: (card: AssetCardView, x: number, y: number) => void;
  onBrowsePointerDown?: (event: PointerEvent<HTMLElement>, card: AssetCardView, ids: ReadonlySet<string>) => boolean;
  onInboxPointerDown?: (event: PointerEvent<HTMLElement>, card: AssetCardView, ids: ReadonlySet<string>) => void;
}

import { useAssetRenameContext } from "../hooks/useAssetRename";
import { mayRenameOnClick } from "../lib/assetRename";
import { DerivedMediaFault } from "./DerivedMediaFault";
import { hasDerivedFault } from "../preview/mediaFaults";
import { AssetNameEditor } from "./AssetNameEditor";
import { supportsCopyrightBadge } from "../lib/copyrightStatus";
import { AssetCopyrightBadge } from "./CopyrightStatusIcon";

const ICONS = { image: FileImage, video: FileVideo, audio: FileAudio, other: File };

function dragActive(): boolean {
  return getDragOwner() !== null;
}

function movedTooFar(start: { x: number; y: number }, event: { clientX: number; clientY: number }): boolean {
  return Math.hypot(event.clientX - start.x, event.clientY - start.y) >= DRAG_THRESHOLD_PX;
}

function AssetCardImpl(props: Props) {
  const { card, thumbHeight, thumbsRoot, selectedIds, onSelect, onOpen, onMenu } = props;
  const ref = useRef<HTMLDivElement>(null);
  const audioPress = useRef<{ id: number; x: number; y: number; released: boolean } | null>(null);
  const [brokenUrl, setBrokenUrl] = useState<string | null>(null);
  const id = card.asset_id;
  const { lane } = props;
  const pending = needsMediaEnrichment(card);
  useEffect(() => () => mediaPriority.leave(lane, id), [lane, id, pending]);
  const selected = props.highlighted;
  const rename = useAssetRenameContext();
  const editing = rename?.session?.assetId === id && rename.session.place === props.lane;
  const lastClick = useRef(-Infinity);

  const onDragPointerDown = useAssetDrag(id, selectedIds);
  // Selectors return primitives so only the hovered card re-renders on preview changes.
  const phase = usePreview((s) => (s.mode === "hover" && isActiveCard(s, id) ? s.phase : null));
  const isAudio = card.media_type === "audio";
  const copyrightStatus = supportsCopyrightBadge(card.media_type) ? card.copyright_status : null;
  // 标识与评级、备注共享紧凑的右上角，避免挤占列表缩略图的格式文字。
  const kindAtBottom = isAudio || !!copyrightStatus;
  const cachedThumb = thumbUrl(thumbsRoot, card);
  const url = cachedThumb !== brokenUrl ? cachedThumb : null;
  const broken = !!cachedThumb && cachedThumb === brokenUrl;
  const fault = hasDerivedFault(card, broken);
  const Icon = ICONS[card.media_type ?? "other"];
  const duration = card.media_type === "video" || card.media_type === "audio" ? formatDuration(card.duration_ms) : "";
  const resTier = formatResolutionTier(card);
  const thumbBadge = [resTier, duration].filter(Boolean).join(" · ");
  const kind = card.ext?.toUpperCase() || MEDIA_LABEL[card.media_type ?? "other"];
  const list = props.layout === "list";
  const secondary = list
    ? [duration, formatFileSize(card.size_bytes)].filter(Boolean).join(" · ")
    : formatFileSize(card.size_bytes);
  const { visibility } = props;
  const reasonText = searchReasonText(props.reasons);
  const style: CSSProperties = {
    width: props.width,
    height: props.height,
    transform: `translate(${props.x}px, ${props.y}px)`,
  };

  return (
    <div
      ref={ref}
      style={style}
      data-asset-id={id}
      aria-label={card.file_name ?? "未命名素材"}
      data-selected={selected || undefined}
      draggable={false}
      className={`group absolute left-0 top-0 cursor-default select-none overflow-hidden transition-[box-shadow,background-color] duration-[180ms] ease-out-quint ${
        list ? `flex items-stretch rounded-ctl ${selected ? "bg-accent-soft ring-1 ring-sky-400/70" : "hover:bg-white/[0.03]"}`
          : `rounded-card bg-ink-2 ${selected ? "shadow-glow ring-2 ring-sky-400" : "ring-1 ring-white/[0.05] hover:ring-white/[0.16]"}`
      }`}
      onMouseEnter={(e) => {
        if (editing || e.buttons || dragActive() || !ref.current) return;
        if (pending) mediaPriority.enter(lane, id);
        trackScrubOrigin(id, e.clientX);
        hoverEnter(card, ref.current);
      }}
      onMouseLeave={(e) => {
        mediaPriority.leave(lane, id);
        audioPress.current = null;
        endScrub(id);
        hoverLeave(id, e.relatedTarget);
      }}
      onPointerMove={(e) => {
        const press = audioPress.current;
        if (press?.id === e.pointerId && movedTooFar(press, e)) audioPress.current = null;
        moveScrub(id, e.currentTarget, e.clientX, e.clientY, e.buttons, dragActive);
      }}
      onPointerDown={(e) => {
        endScrub(id);
        const activeAudio = isAudio && (phase === "loading" || phase === "playing");
        audioPress.current = activeAudio && e.button === 0 && e.isPrimary && !dragActive()
          ? { id: e.pointerId, x: e.clientX, y: e.clientY, released: false }
          : null;
        if (e.button === 0 && !activeAudio) cancelHover();
        if (props.onInboxPointerDown) props.onInboxPointerDown(e, card, selectedIds);
        else if (!props.onBrowsePointerDown?.(e, card, selectedIds)) onDragPointerDown(e);
      }}
      onPointerUp={(e) => {
        const press = audioPress.current;
        if (press?.id !== e.pointerId) return;
        if (e.button === 0 && !movedTooFar(press, e)) press.released = true;
        else audioPress.current = null;
      }}
      onPointerCancel={() => { audioPress.current = null; endScrub(id); }}
      onClick={(e) => {
        const shortPress = audioPress.current?.released;
        audioPress.current = null;
        if (shortPress && !dragActive()) seekHoverAudio(id, e.currentTarget, e.clientX);
        const now = performance.now();
        const elapsed = now - lastClick.current;
        lastClick.current = now;
        if (!(e.ctrlKey || e.shiftKey || e.metaKey || e.altKey) && selected && selectedIds.size === 1
          && e.target instanceof Element && e.target.closest("[data-asset-name]") && mayRenameOnClick(e.detail, elapsed)
          && rename?.start(card, props.lane)) return;
        onSelect(card, e);
      }}
      onDoubleClick={(e) => { if (!e.ctrlKey && !e.shiftKey) onOpen(card); }}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(card, e.clientX, e.clientY);
      }}
    >
      <div data-thumb className={`relative overflow-hidden ${isAudio ? "waveform-surface" : "bg-ink-1"} ${list ? "rounded-l-ctl" : ""}`} style={{ height: thumbHeight, width: list ? Math.min(100, props.width / 3) : undefined, flexShrink: 0 }}>
        {url ? (
          <img
            src={url}
            alt=""
            draggable={false}
            decoding="async"
            className={`h-full w-full ${isAudio ? "object-contain" : "object-cover"}`}
            onError={() => setBrokenUrl(url)}
          />
        ) : fault && !list ? (
          <div className="grid h-full place-items-center"><DerivedMediaFault card={card} broken={broken} /></div>
        ) : (
          <div className="grid h-full w-full place-items-center text-white/[0.16]">
            <Icon size={Math.min(40, Math.max(22, thumbHeight / 4))} strokeWidth={1.3} />
            {pending && <span data-media-pending title="路径已登记，媒体信息待补齐"
              className="absolute bottom-1.5 right-1.5 rounded-[4px] bg-black/60 px-1 py-px text-[10px] leading-[14px] text-zinc-300">待补齐</span>}
          </div>
        )}
        <div className="absolute inset-x-1.5 top-1.5 flex items-start justify-end gap-1">
          {visibility.kind && !kindAtBottom && (
            <span className="mr-auto min-w-0 truncate rounded-[4px] bg-black/60 px-1 py-px text-[10px] font-semibold leading-[14px] tracking-wide text-zinc-100" title={kind}>
              {kind}
            </span>
          )}
          {card.rating > 0 && (
            <span data-rating={card.rating} className="shrink-0 rounded-[4px] bg-black/60 px-1 py-px text-[10px] font-medium leading-[14px] tabular-nums text-amber-300">
              ★{card.rating}
            </span>
          )}
          {card.has_note && (
            <span title="有备注" className="shrink-0 rounded-[4px] bg-black/60 p-[3px] text-amber-300">
              <StickyNote size={10} />
            </span>
          )}
          {copyrightStatus && <AssetCopyrightBadge status={copyrightStatus} manual={card.copyright_status_manual} source={card.copyright_source} />}
        </div>
        {visibility.kind && kindAtBottom && (
          <span className="absolute bottom-1.5 left-1.5 rounded-[4px] bg-black/60 px-1 py-px text-[10px] font-semibold leading-[14px] tracking-wide text-zinc-100">
            {kind}
          </span>
        )}
        {!list && visibility.secondary && thumbBadge && (
          <span className="absolute bottom-1.5 right-1.5 rounded-[4px] bg-black/70 px-1.5 py-px text-[10px] font-medium leading-[14px] tabular-nums text-zinc-100">
            {thumbBadge}
          </span>
        )}
        {phase === "charging" && (
          <span className="absolute inset-x-0 bottom-0 h-[2px] bg-white/10">
            <span className="charge-bar block h-full bg-sky-400 shadow-[0_0_6px_var(--color-accent)]" style={{ "--charge-duration": `${HOVER_DELAY_MS}ms` } as CSSProperties} />
          </span>
        )}
      </div>
      <div className={`flex min-w-0 flex-col justify-center leading-tight ${reasonText ? "" : "gap-0.5"} ${list ? "flex-1 px-3" : "h-10 px-2"}`}>
        {editing ? <AssetNameEditor id={id} place={props.lane} /> : visibility.name && <span data-asset-name className={`truncate text-[12px] ${selected ? "text-white" : "text-zinc-100"}`} title={card.file_name ?? ""}>
          {card.file_name ?? "（未命名）"}
        </span>}
        {list && fault && !editing && <DerivedMediaFault card={card} broken={broken} />}
        {!editing && !(list && fault) && visibility.secondary && secondary && <span className="truncate text-[11px] tabular-nums text-fg-muted">
          {secondary}
        </span>}
        {!editing && reasonText && (
          <span data-testid="ai-hit-reason" className="flex min-w-0 gap-1 text-[10px] text-sky-200" title={reasonText}>
            {reasonText.split(" · ").slice(0, 2).map((reason) => (
              <span key={reason} className="min-w-0 truncate rounded-full bg-accent-soft px-1.5">{reason}</span>
            ))}
          </span>
        )}
      </div>
    </div>
  );
}

export const AssetCard = memo(AssetCardImpl);
