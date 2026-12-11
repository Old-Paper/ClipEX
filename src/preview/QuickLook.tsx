// 职责：空格全屏快速预览的外框：标题、上一项/下一项、系统打开与关闭，以及图片/降级内容。
// 输入：preview store（quicklook 模式）、当前已加载的卡片列表与导航回调。
// 输出：无边框暗色模态；视频/音频复用 MediaStage 的单例元素，本组件不创建媒体标签。
import { ChevronLeft, ChevronRight, ExternalLink, FileQuestion, Loader2, Pause, Play, X } from "lucide-react";
import { useRef, useState } from "react";
import { MediaEngineLink } from "../components/MediaEngineLink";
import { AudioContainerCover } from "./AudioContainerCover";
import { AudioWaveform, AudioWaveformProgress, AudioWaveformTime } from "./AudioWaveform";
import { needsVideoSession } from "./videoSession";
import { canShowOriginalImage, formatDuration, formatResolution, isProfessionalStill } from "../lib/media";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { TagSummary } from "../types/generated/TagSummary";
import { closeQuickLook, togglePause } from "./engine";
import { openExternal, useDecodedImage } from "./helpers";
import { LiveVideoControls } from "./LiveVideoControls";
import { QuickLookTagPopover } from "./QuickLookTagPopover";
import { usePreview } from "./store";
import { VolumeSpeakerControl } from "./VolumeSpeakerControl";
import { useTransportKeys } from "./useTransportKeys";

interface Props {
  items: AssetCardView[];
  selectedIds?: readonly string[];
  onNavigate: (delta: number) => void;
  tags?: TagSummary[];
  onTagsChanged?: () => void;
}

export function QuickLook({ items, selectedIds, onNavigate, tags = [], onTagsChanged }: Props) {
  const mode = usePreview((s) => s.mode);
  const card = usePreview((s) => s.card);
  const phase = usePreview((s) => s.phase);
  const src = usePreview((s) => s.src);
  const thumb = usePreview((s) => s.thumb);
  const reason = usePreview((s) => s.reason);
  const audioOnly = usePreview((s) => s.audioOnly);
  const cover = usePreview((s) => s.cover);
  const backdropPressed = useRef(false);
  useTransportKeys();
  const active = mode === "quicklook" && !!card;
  const isImage = card?.media_type === "image";
  const still = isProfessionalStill(card?.ext ?? null);
  const original = useDecodedImage(
    active && isImage && !still && phase === "playing" && canShowOriginalImage(card?.ext ?? null) ? src : null,
  );
  const full = still ? src : original;
  if (!active || !card) return null;

  const count = selectedIds?.length ?? items.length;
  const liveCard = items.find((c) => c.asset_id === card.asset_id) ?? card;
  const index = selectedIds?.indexOf(card.asset_id) ?? items.findIndex((c) => c.asset_id === card.asset_id);
  const kind = card.media_type ?? "other";
  const negotiated = needsVideoSession(card);
  const canOpen = kind === "image" || kind === "video" || kind === "audio";
  const resolution = audioOnly || kind === "audio" ? null : formatResolution(card);
  const meta = [card.ext?.toUpperCase(), resolution, formatDuration(card.duration_ms)]
    .filter((v) => v && v !== "—")
    .join(" · ");

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="快速预览"
      className="fixed inset-0 z-40 animate-fade-in bg-ink-0/[0.97]"
      onPointerDown={(e) => { backdropPressed.current = e.button === 0 && e.target === e.currentTarget; }}
      onPointerCancel={() => { backdropPressed.current = false; }}
      onClick={(e) => {
        const close = backdropPressed.current && e.target === e.currentTarget;
        backdropPressed.current = false;
        if (close) closeQuickLook();
      }}
    >
      <header className="absolute inset-x-0 top-0 z-[70] flex h-12 items-center gap-3 border-b border-line bg-ink-1/95 px-4 text-[13px]">
        <span className="truncate font-medium text-zinc-100">{card.file_name}</span>
        <span className="shrink-0 text-[11px] tracking-wide text-fg-faint">{meta}</span>
        {liveCard.rating > 0 && (
          <span className="shrink-0 rounded-[4px] bg-amber-400/15 px-1.5 py-px text-[11px] font-medium tabular-nums text-amber-300">
            ★{liveCard.rating}
          </span>
        )}
        <span className="ml-auto shrink-0 text-[11px] tabular-nums text-fg-muted">
          {index >= 0 ? `${index + 1} / ${count}` : ""}
        </span>
        {onTagsChanged && <QuickLookTagPopover assetId={card.asset_id} tags={tags} onChanged={onTagsChanged} />}
        {canOpen && (kind !== "audio" || negotiated) && (
          <button
            type="button"
            onClick={() => openExternal(card.asset_id)}
            className="inline-flex h-7 items-center gap-1.5 rounded-ctl px-2.5 text-[12px] text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.97]"
          >
            <ExternalLink size={13} /> 系统默认打开
          </button>
        )}
        <button
          type="button"
          title="关闭（Esc / 空格）"
          aria-label="关闭"
          onClick={closeQuickLook}
          className="grid size-7 place-items-center rounded-ctl text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94]"
        >
          <X size={16} />
        </button>
      </header>

      {/* Measured by useSceneZoom: opacity-only entrance, never translate/scale here. */}
      <div data-quicklook-viewport className={`pointer-events-none absolute left-[72px] right-[72px] top-14 flex animate-[clipex-fade-in_340ms_var(--ease-out-expo)_both] items-center justify-center overflow-hidden ${
        negotiated ? "bottom-20" : "bottom-10"
      }`}>
        {phase === "fallback" ? (
          <Fallback thumb={thumb} reason={reason} canOpen={canOpen} assetId={card.asset_id}
            audioOnly={audioOnly} cover={cover} showEngineLink={negotiated || kind === "audio"} />
        ) : isImage ? (
          still ? (
            <StillFrame key={card.asset_id} thumb={thumb} full={full} />
          ) : (full ?? thumb) ? (
            <img data-quicklook-zoom data-quicklook-content="image" src={full ?? thumb ?? undefined} alt="" draggable={false}
              className="pointer-events-auto max-h-full max-w-full object-contain" />
          ) : (
            <Loader2 className="animate-spin text-fg-faint" />
          )
        ) : audioOnly ? (
          <AudioContainerCover cover={cover} />
        ) : negotiated ? (
          phase === "loading" &&
          (thumb ? (
            <img data-quicklook-zoom data-quicklook-content="video" src={thumb} alt="" draggable={false}
              className="pointer-events-auto max-h-full max-w-full object-contain" />
          ) : (
            <Loader2 className="animate-spin text-fg-faint" />
          ))
        ) : kind === "audio" ? (
          <AudioPanel assetId={card.asset_id} />
        ) : (
          <Loader2 className="animate-spin text-fg-faint" />
        )}
        {isImage && !still && !full && phase === "playing" && (
          <span className="absolute bottom-1 right-1 rounded-full border border-line-strong bg-ink-2/95 px-2 py-0.5 text-[11px] text-fg-muted shadow-float">
            {canShowOriginalImage(card.ext) ? "载入原图…" : "此格式仅显示 320px 预览"}
          </span>
        )}
      </div>

      {negotiated && phase !== "fallback" && <LiveVideoControls key={card.asset_id} />}
      <NavButton side="left" disabled={index <= 0} onClick={() => onNavigate(-1)} />
      <NavButton side="right" disabled={index < 0 || index >= count - 1} onClick={() => onNavigate(1)} />
      <footer className="pointer-events-none absolute inset-x-0 bottom-0 z-[70] flex h-9 items-center justify-center text-[11px] tracking-wide text-fg-faint/80">
        ← → 切换 · 0–5 评分 · T 打标 · Ctrl + 滚轮 缩放 · Esc / 空格 关闭
      </footer>
    </div>
  );
}

function StillFrame({ thumb, full }: { thumb: string | null; full: string | null }) {
  const [decoded, setDecoded] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const ready = full !== null && decoded === full;
  const broken = full !== null && failed === full;
  const fit = "pointer-events-auto max-h-full max-w-full object-contain";
  return (
    <>
      {!ready && (thumb ? (
        <img data-quicklook-zoom data-quicklook-content="image" data-still-quality="thumb" src={thumb}
          alt="" draggable={false} className={fit} />
      ) : !broken && <Loader2 className="animate-spin text-fg-faint" />)}
      {full && !broken && (
        <img key={full} src={full} alt="" draggable={false} referrerPolicy="no-referrer"
          data-quicklook-zoom data-quicklook-content="image" data-still-quality={ready ? "full" : "loading"}
          className={ready ? fit : "pointer-events-none invisible absolute max-h-full max-w-full"}
          onLoad={({ currentTarget }) => {
            void currentTarget.decode().then(() => setDecoded(full), () => setFailed(full));
          }}
          onError={() => setFailed(full)} />
      )}
      {broken && (
        <p data-quicklook-content="fallback" className="absolute bottom-0 rounded-full border border-line-strong bg-ink-2/95 px-3 py-1 text-[12px] text-zinc-300 shadow-float">
          高清代理暂不可用，请关闭预览后重试
        </p>
      )}
    </>
  );
}

const PANEL_BUTTON = "grid size-8 place-items-center rounded-ctl bg-white/[0.06] text-zinc-100 hover:bg-white/[0.1] active:scale-[.94]";

function AudioPanel({ assetId }: { assetId: string }) {
  const ready = usePreview((s) => s.phase === "playing");
  const paused = usePreview((s) => s.paused);
  return (
    <div data-quicklook-content="audio"
      className="pointer-events-auto w-full max-w-[min(760px,max(180px,calc((100vh-180px)*1.7778)))] animate-stage-in">
      <AudioWaveform />
      <AudioWaveformProgress />
      <div className="mt-1.5 flex flex-wrap items-center gap-2 text-[12px] text-zinc-300">
        <button type="button" disabled={!ready} aria-label={paused ? "播放" : "暂停"}
          className={`${PANEL_BUTTON} disabled:opacity-40`}
          onClick={togglePause}>
          {paused ? <Play size={15} /> : <Pause size={15} />}
        </button>
        <AudioWaveformTime />
        <div className="ml-auto">
          <VolumeSpeakerControl placement="quicklook" className={PANEL_BUTTON} />
        </div>
        <button type="button" onClick={() => openExternal(assetId)}
          className="inline-flex h-8 items-center gap-1.5 rounded-ctl bg-white/[0.06] px-2.5 text-zinc-200 hover:bg-white/[0.1] hover:text-zinc-100 active:scale-[.97]">
          <ExternalLink size={13} /> 用系统默认打开
        </button>
      </div>
    </div>
  );
}

function Fallback(props: {
  thumb: string | null;
  reason: string | null;
  canOpen: boolean;
  assetId: string;
  audioOnly: boolean;
  cover: string | null;
  showEngineLink: boolean;
}) {
  return (
    <div data-quicklook-content="fallback"
      className="pointer-events-auto flex max-h-full max-w-full animate-stage-in flex-col items-center gap-4">
      {props.audioOnly ? (
        <AudioContainerCover cover={props.cover} />
      ) : props.thumb ? (
        <img src={props.thumb} alt="" className="max-h-[60vh] max-w-full rounded-card object-contain opacity-80 shadow-dialog" />
      ) : (
        <FileQuestion size={56} strokeWidth={1.2} className="text-fg-faint" />
      )}
      <p className="text-[13px] text-zinc-300">{props.reason}</p>
      {props.showEngineLink && <MediaEngineLink />}
      {props.canOpen && (
        <button
          type="button"
          onClick={() => openExternal(props.assetId)}
          className="inline-flex h-8 items-center gap-1.5 rounded-ctl bg-sky-500 px-3 text-[12px] font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97]"
        >
          <ExternalLink size={14} /> 用系统播放器打开
        </button>
      )}
    </div>
  );
}

function NavButton(props: { side: "left" | "right"; disabled: boolean; onClick: () => void }) {
  const Icon = props.side === "left" ? ChevronLeft : ChevronRight;
  return (
    <button
      type="button"
      disabled={props.disabled}
      onClick={props.onClick}
      aria-label={props.side === "left" ? "上一项" : "下一项"}
      className={`absolute top-1/2 z-[70] grid size-10 -translate-y-1/2 place-items-center rounded-full border border-line-strong bg-ink-2/90 text-zinc-300 shadow-float hover:bg-ink-3 hover:text-zinc-100 active:scale-[.94] disabled:opacity-20 disabled:shadow-none ${
        props.side === "left" ? "left-4" : "right-4"
      }`}
    >
      <Icon size={20} />
    </button>
  );
}
