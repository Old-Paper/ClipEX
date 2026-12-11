// 职责：中栏虚拟网格与列表：ResizeObserver 计算列数，预计算等高卡片，近底续载与空状态引导。
// 输入：分页卡片、缩略图尺寸偏好、选中项与交互回调；@tanstack/react-virtual 多列 lanes。
// 输出：只渲染视口及少量预取的静态卡片；滚动即取消悬停预览，避免离屏解码。
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ComponentProps, type ReactNode } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { FolderPlus, Loader2, SearchX } from "lucide-react";
import { CARD_CAPTION_PX, GRID_GAP_PX } from "../lib/media";
import { cancelHover } from "../preview/engine";
import { endScrub } from "../preview/scrub";
import type { AssetPages } from "../hooks/useAssetPages";
import type { AssetCardView } from "../types/generated/AssetCardView";
import { DEFAULT_BROWSE_PREFERENCES, type BrowseLayout, type CardVisibility } from "../lib/browsePreferences";
import { useMarquee } from "../hooks/useMarquee";
import { rowAnchor } from "../lib/zoom";
import type { Modifiers } from "../lib/selection";
import { AssetCard } from "./AssetCard";
import { mediaPriority } from "../api/mediaEnrichment";
import { visiblePendingIds } from "../lib/mediaPriority";

const PAD = 14;

function stopGridHover() {
  endScrub();
  cancelHover();
}

interface Props extends Pick<ComponentProps<typeof AssetCard>, "onInboxPointerDown"> {
  pages: AssetPages;
  lane: "browse" | "inbox";
  hasRoots: boolean;
  rootsLoaded: boolean;
  scanning: boolean;
  thumbSize: number;
  layout?: BrowseLayout;
  cardVisibility?: CardVisibility;
  thumbsRoot: string | null;
  selectedIds: ReadonlySet<string>;
  onMarqueeStart: () => void;
  onClearSelection: () => void;
  onMarquee: (hits: ReadonlySet<string>, keys: Modifiers) => void;
  scrollTarget: { id: string } | null;
  onSelect: (card: AssetCardView, modifiers: { ctrlKey: boolean; shiftKey: boolean }) => void;
  onOpen: (card: AssetCardView) => void;
  onMenu: (card: AssetCardView, x: number, y: number) => void;
  onAddFolder: () => void;
  emptyMessage?: string;
  header?: ReactNode;
  onBrowsePointerDown?: ComponentProps<typeof AssetCard>["onBrowsePointerDown"];
}

export function AssetGrid(props: Props) {
  const { pages, thumbSize, layout = "grid", cardVisibility = DEFAULT_BROWSE_PREFERENCES.card } = props;
  const list = layout === "list";
  const { items } = pages;
  const scrollRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const headRef = useRef<HTMLDivElement>(null);
  const [headHeight, setHeadHeight] = useState(0);

  useLayoutEffect(() => {
    const head = headRef.current;
    if (!head) return;
    const measure = () => setHeadHeight(head.offsetHeight);
    const observer = new ResizeObserver(measure);
    measure();
    observer.observe(head);
    return () => observer.disconnect();
  }, []);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const observer = new ResizeObserver(([entry]) => setWidth(Math.floor(entry.contentRect.width)));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const inner = Math.max(0, width - PAD * 2);
  const lanes = list ? 1 : Math.max(1, Math.floor((inner + GRID_GAP_PX) / (thumbSize + GRID_GAP_PX)));
  const colWidth = Math.max(1, Math.floor((inner - GRID_GAP_PX * (lanes - 1)) / lanes));

  const thumbHeight = list ? 56 : Math.round(colWidth * 9 / 16);
  const height = list ? thumbHeight : thumbHeight + CARD_CAPTION_PX;
  const marquee = useMarquee({ scrollRef, items, epoch: pages.epoch,
    grid: { left: PAD, top: PAD + headHeight, lanes, width: colWidth, height, gap: GRID_GAP_PX },
    onStart: () => { stopGridHover(); props.onMarqueeStart(); }, onClear: props.onClearSelection, onCommit: props.onMarquee });
  const estimateSize = useCallback(() => height, [height]);
  const getItemKey = useCallback((i: number) => items[i].asset_id, [items]);
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => scrollRef.current,
    estimateSize,
    getItemKey,
    lanes,
    gap: GRID_GAP_PX,
    overscan: 2,
    scrollMargin: headHeight,
    paddingStart: PAD,
    paddingEnd: PAD,
  });

  const previousGrid = useRef({ height, lanes, headHeight, thumbSize, epoch: pages.epoch, items, layout });
  useLayoutEffect(() => {
    const previous = previousGrid.current;
    previousGrid.current = { height, lanes, headHeight, thumbSize, epoch: pages.epoch, items, layout };
    const el = scrollRef.current;
    if (!el || previous.epoch !== pages.epoch || previous.layout !== layout) return;
    const resized = !list && previous.thumbSize !== thumbSize;
    if (!resized && previous.items === items) return;
    const anchor = rowAnchor(el.scrollTop, PAD + previous.headHeight, previous.height + GRID_GAP_PX, previous.lanes, previous.items.length);
    if (!anchor) return;
    const id = previous.items[anchor.index].asset_id;
    const index = items[anchor.index]?.asset_id === id ? anchor.index : items.findIndex((card) => card.asset_id === id);
    if (!resized && (index < 0 || (index === anchor.index && previous.headHeight === headHeight))) return;
    if (resized) virtualizer.measure();
    const step = height + GRID_GAP_PX;
    el.scrollTop = PAD + headHeight + Math.floor(Math.max(0, index) / lanes) * step + Math.min(anchor.inset, step - 1);
  }, [height, lanes, headHeight, thumbSize, pages.epoch, items, layout, list, virtualizer]);

  // All lanes share the same exact height, independent of metadata and visibility settings.
  useLayoutEffect(() => {
    virtualizer.measure();
  }, [virtualizer, height, lanes, pages.epoch, headHeight]);

  const virtualItems = virtualizer.getVirtualItems();
  const { lane } = props;
  function reportViewport() {
    const viewport = scrollRef.current;
    if (viewport) mediaPriority.viewport(lane, visiblePendingIds(items, virtualItems, viewport.scrollTop, viewport.clientHeight));
  }
  useEffect(reportViewport);
  useEffect(() => () => mediaPriority.viewport(lane, []), [lane]);
  const lastIndex = virtualItems.length ? virtualItems[virtualItems.length - 1].index : -1;
  useEffect(() => {
    if (pages.hasMore && !pages.loading && lastIndex >= items.length - 1 - lanes * 3) pages.loadMore();
  }, [lastIndex, items.length, lanes, pages]);

  useLayoutEffect(() => {
    if (pages.epoch && scrollRef.current) scrollRef.current.scrollTop = 0;
  }, [pages.epoch, layout]);

  const { scrollTarget } = props;
  useEffect(() => {
    if (!scrollTarget) return;
    for (let i = 0; i < virtualizer.options.count; i++) {
      if (virtualizer.options.getItemKey(i) !== scrollTarget.id) continue;
      virtualizer.scrollToIndex(i, { align: "auto" });
      break;
    }
  }, [scrollTarget, virtualizer]);

  return (
    <div
      ref={scrollRef}
      tabIndex={-1}
      data-asset-layout={layout}
      data-grid-lane={props.lane}
      data-grid-columns={lanes}
      className="relative h-full overflow-y-auto overflow-x-hidden"
      onPointerDown={marquee.onPointerDown}
      onScroll={stopGridHover}
      onWheel={stopGridHover}
    >
      <div ref={headRef}>{props.header}</div>
      {items.length === 0 ? (
        <div className={props.header ? "min-h-40 py-6" : "h-full"}><EmptyState {...props} /></div>
      ) : (
        <div className="relative w-full" style={{ height: virtualizer.getTotalSize() }}>
          {virtualItems.map((v) => {
            const card = items[v.index];
            return (
              <AssetCard
                key={v.key}
                card={card}
                lane={props.lane}
                reasons={pages.reasons.get(card.asset_id)}
                x={PAD + v.lane * (colWidth + GRID_GAP_PX)}
                y={v.start - headHeight}
                width={colWidth}
                height={v.size}
                thumbHeight={thumbHeight}
                layout={layout}
                visibility={cardVisibility}
                thumbsRoot={props.thumbsRoot}
                selectedIds={props.selectedIds}
                highlighted={marquee.effectiveSelected(v.index, props.selectedIds.has(card.asset_id))}
                onSelect={props.onSelect}
                onOpen={props.onOpen}
                onMenu={props.onMenu}
                onInboxPointerDown={props.onInboxPointerDown}
                onBrowsePointerDown={props.onBrowsePointerDown}
              />
            );
          })}
        </div>
      )}
      {marquee.box && <div aria-hidden="true" className="pointer-events-none absolute z-20 rounded-[3px] border border-sky-400/80 bg-sky-400/[0.12]"
        style={{ left: marquee.box.left, top: marquee.box.top, width: Math.max(1, marquee.box.right - marquee.box.left),
          height: Math.max(1, marquee.box.bottom - marquee.box.top) }} />}
      {pages.loading && items.length > 0 && (
        <div className="pointer-events-none sticky bottom-3 flex justify-center">
          <span className="flex animate-rise-in items-center gap-1.5 rounded-full border border-line-strong bg-ink-3 px-3 py-1 text-[11px] text-fg-muted shadow-float">
            <Loader2 size={12} className="animate-spin text-sky-300" /> 加载更多…
          </span>
        </div>
      )}
    </div>
  );
}

function EmptyState(props: Props) {
  const { pages } = props;
  if (!props.rootsLoaded || (pages.loading && pages.total === null)) {
    return (
      <div className="grid h-full place-items-center text-fg-faint">
        <Loader2 size={20} className="animate-spin" />
      </div>
    );
  }
  if (!props.hasRoots) {
    return (
      <div className="flex h-full animate-rise-in flex-col items-center justify-center gap-4 px-6 text-center">
        <div className="grid size-16 place-items-center rounded-[14px] bg-ink-2 text-sky-300/80 ring-1 ring-line-strong shadow-[inset_0_1px_0_rgb(255_255_255/.04)]">
          <FolderPlus size={30} strokeWidth={1.4} />
        </div>
        <div className="max-w-sm">
          <p className="text-[15px] font-medium text-zinc-100">还没有挂载素材文件夹</p>
          <p className="mt-1.5 text-[12px] leading-relaxed text-fg-muted">ClipEX 只建立本地索引，不复制、不移动你的原始文件。</p>
        </div>
        <button
          type="button"
          onClick={props.onAddFolder}
          className="h-8 rounded-ctl bg-sky-500 px-3.5 text-[12px] font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97]"
        >
          添加素材文件夹
        </button>
      </div>
    );
  }
  return (
    <div className="flex h-full animate-rise-in flex-col items-center justify-center gap-3 px-6 text-center">
      <div className="grid size-14 place-items-center rounded-[12px] bg-ink-2 text-fg-faint ring-1 ring-line">
        <SearchX size={26} strokeWidth={1.4} />
      </div>
      <p className="max-w-md text-[13px] text-zinc-300">
        {pages.error ? `加载失败：${pages.error}` : props.scanning ? "正在登记素材路径，完成后自动显示…" : (props.emptyMessage ?? "当前筛选下没有素材")}
      </p>
      {!pages.error && !props.scanning && !props.emptyMessage && <p className="-mt-1.5 text-[12px] text-fg-faint">可尝试切换筛选，或点击顶部「重新扫描」。</p>}
    </div>
  );
}
