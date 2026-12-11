// 职责：悬停图片的单例高清放大浮层：先显示 320px 封面，原图后台解码完成后无缝替换。
// 输入：preview store 的锚点矩形、卡片尺寸、封面与原图 URL。
// 输出：自动避开屏幕边缘的固定定位浮层；不拦截鼠标，避免误触发卡片离开。
import { Loader2 } from "lucide-react";
import { canShowOriginalImage, thumbRatio } from "../lib/media";
import { useDecodedImage } from "./helpers";
import { usePreview, type AnchorRect } from "./store";

const MARGIN = 12;
/** Hover zoom skips originals above this pixel count; Quick Look still loads them. */
const HOVER_MAX_PIXELS = 50_000_000;

export function placeZoom(anchor: AnchorRect, ratio: number, vw: number, vh: number) {
  let width = Math.min(vw * 0.5, 760);
  let height = width * ratio;
  const maxH = vh - MARGIN * 2;
  if (height > maxH) {
    height = maxH;
    width = height / ratio;
  }
  // Prefer the right side of the card, then the left, then centre over it, clamped to the viewport.
  let left = anchor.left + anchor.width + MARGIN;
  if (left + width > vw - MARGIN) left = anchor.left - MARGIN - width;
  if (left < MARGIN) left = anchor.left + anchor.width / 2 - width / 2;
  left = Math.max(MARGIN, Math.min(vw - MARGIN - width, left));
  let top = anchor.top + anchor.height / 2 - height / 2;
  top = Math.max(MARGIN, Math.min(vh - MARGIN - height, top));
  return { left, top, width, height };
}

export function ImageZoom() {
  const anchor = usePreview((s) => s.anchor);
  const card = usePreview((s) => s.card);
  const thumb = usePreview((s) => s.thumb);
  const src = usePreview((s) => s.src);
  const phase = usePreview((s) => s.phase);
  const reason = usePreview((s) => s.reason);
  const pixels = (card?.width ?? 0) * (card?.height ?? 0);
  const wantOriginal =
    phase === "playing" && !!card && canShowOriginalImage(card.ext) && pixels <= HOVER_MAX_PIXELS;
  const full = useDecodedImage(wantOriginal ? src : null);
  if (!anchor || !card || phase === "charging" || phase === "idle") return null;
  const box = placeZoom(anchor, thumbRatio(card), window.innerWidth, window.innerHeight);
  const shown = full ?? thumb;
  return (
    <div
      className="pointer-events-none fixed z-50 animate-pop-in overflow-hidden rounded-card bg-ink-0 shadow-dialog"
      style={box}
    >
      {shown ? (
        <img src={shown} alt="" draggable={false} className="h-full w-full object-contain" />
      ) : (
        <div className="grid h-full place-items-center text-fg-faint">
          <Loader2 size={18} className="animate-spin" />
        </div>
      )}
      <div className="absolute inset-x-0 bottom-0 flex justify-between bg-gradient-to-t from-black/75 via-black/30 to-transparent px-2.5 pb-1.5 pt-6 text-[11px] text-zinc-200">
        <span className="truncate">{card.file_name}</span>
        <span className="shrink-0 pl-2 tabular-nums text-fg-muted">
          {phase === "fallback" ? reason : full ? "原图" : wantOriginal ? "载入原图…" : "320px 预览"}
        </span>
      </div>
    </div>
  );
}
