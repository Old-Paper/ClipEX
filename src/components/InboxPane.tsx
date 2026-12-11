// 职责：未分类整理的横向分隔条与右侧素材窗格。
// 输入：当前库直属未分类分页及可复用的普通卡片动作。
// 输出：默认均分、支持键盘及指针调整的双栏布局。
import { useState, type ComponentProps, type ReactNode } from "react";
import { X } from "lucide-react";
import { AssetGrid } from "./AssetGrid";

const MIN = 25;
const MAX = 75;

export function InboxPane({ grid, onClose, children, dragging }: {
  grid: ComponentProps<typeof AssetGrid> | null;
  onClose: () => void;
  children: ReactNode;
  dragging: boolean;
}) {
  const [width, setWidth] = useState(50);
  function resize(value: number) { setWidth(Math.min(MAX, Math.max(MIN, value))); }
  return (
    <div className="flex min-w-0 flex-1">
      {children}
      {grid && <>
        <div data-inbox-resizer role="separator" aria-label="调整未分类整理分栏" aria-orientation="vertical"
          aria-valuenow={width} aria-valuemin={MIN} aria-valuemax={MAX} tabIndex={0}
          className="relative z-10 w-px shrink-0 cursor-col-resize touch-none bg-line outline-none transition-[background-color,box-shadow] duration-200 ease-out-quint before:absolute before:inset-y-0 before:-left-1 before:-right-1 before:content-[''] hover:bg-sky-400 hover:shadow-[0_0_6px_var(--color-accent)] focus-visible:bg-sky-400 focus-visible:shadow-[0_0_0_2px_var(--color-accent-soft)] active:bg-sky-400"
          onPointerDown={(event) => { if (event.button === 0) event.currentTarget.setPointerCapture(event.pointerId); }}
          onPointerMove={(event) => {
            const handle = event.currentTarget;
            if (!handle.hasPointerCapture(event.pointerId)) return;
            const area = handle.parentElement?.getBoundingClientRect();
            if (area?.width) resize(Math.round((area.right - event.clientX) / area.width * 100));
          }}
          onKeyDown={(event) => {
            const change = event.key === "ArrowLeft" ? width + 5 : event.key === "ArrowRight" ? width - 5 : null;
            const next = event.key === "Home" ? MIN : event.key === "End" ? MAX : change;
            if (next === null) return;
            event.preventDefault();
            resize(next);
          }} />
        <section data-inbox-pane data-inbox-dragging={dragging || undefined} aria-label="未分类整理" style={{ flexBasis: `${width}%` }}
          className="flex min-w-0 shrink-0 animate-drawer-in flex-col bg-ink-1">
          <header className="flex min-h-9 shrink-0 items-center gap-2 border-b border-line pl-3.5 pr-1.5 text-[12px]">
            <strong className="shrink-0 font-medium text-zinc-100">未分类整理</strong>
            <span className="min-w-0 flex-1 truncate text-[11px] text-fg-faint" title="拖到左侧目录或当前目录以移动">拖到左侧目录或当前目录以移动</span>
            <button type="button" aria-label="收起未分类整理" onClick={onClose}
              className="grid size-7 shrink-0 place-items-center rounded-ctl text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94]"><X size={14} /></button>
          </header>
          <div className="min-h-0 flex-1"><AssetGrid {...grid} emptyMessage="未分类目录中没有素材" /></div>
        </section>
      </>}
    </div>
  );
}
