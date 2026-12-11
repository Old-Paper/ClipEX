// 职责：调整和折叠标签区，并恢复本机分区比例。
// 输入：侧栏尺寸、拖动位置与标签树。
// 输出：受上下限约束的目录和标签分区。
import { ChevronRight, Tags, X } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import type { Library } from "../hooks/useLibrary";
import { DEFAULT_TAG_RATIO, tagHeight } from "../lib/folderSidebar";
import { TagTree } from "./TagTree";
const KEY = "clipex.sidebar.tag-ratio";

export function TagSection({ lib, onSelect }: { lib: Library; onSelect: () => void }) {
  const [open, setOpen] = useState(true);
  const id = useId();
  const section = useRef<HTMLElement>(null);
  const [height, setHeight] = useState(0);
  const [ratio, setRatio] = useState(() => {
    try {
      const value = Number(localStorage.getItem(KEY));
      if (value > 0 && value < 1) return value;
    } catch { /* Session only. */ }
    return DEFAULT_TAG_RATIO;
  });
  useLayoutEffect(() => {
    const sidebar = section.current?.parentElement;
    if (!sidebar) return;
    const measure = () => setHeight(sidebar.clientHeight);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(sidebar);
    return () => observer.disconnect();
  }, []);
  function save(next: number) {
    setRatio(next);
    try { localStorage.setItem(KEY, String(next)); } catch { /* Session only. */ }
  }
  const pixels = tagHeight(height, ratio);
  return (
    <>
    {open && <div role="separator" tabIndex={0} aria-label="调整标签区高度" aria-orientation="horizontal"
      aria-valuenow={Math.round(pixels)} className="folder-divider" onDoubleClick={() => save(DEFAULT_TAG_RATIO)}
      onPointerDown={(event) => { if (event.button === 0) event.currentTarget.setPointerCapture(event.pointerId); }}
      onPointerMove={(event) => {
        if (!event.currentTarget.hasPointerCapture(event.pointerId) || height <= 8) return;
        const bottom = section.current!.parentElement!.getBoundingClientRect().bottom;
        const available = height - 8;
        save(tagHeight(height, (bottom - event.clientY - 4) / available) / available);
      }} onKeyDown={(event) => {
        if (!["ArrowUp", "ArrowDown", "Home"].includes(event.key) || height <= 8) return;
        event.preventDefault();
        const next = (pixels + (event.key === "ArrowUp" ? 10 : -10)) / (height - 8);
        save(event.key === "Home" ? DEFAULT_TAG_RATIO : tagHeight(height, next) / (height - 8));
      }} />}
    <section ref={section} style={open ? { height: pixels, minHeight: 100 } : undefined} className="flex shrink-0 flex-col px-2 pb-2 pt-1" aria-label="标签">
      <div className="flex items-center gap-0.5">
        <button type="button" aria-expanded={open} aria-controls={id} onClick={() => setOpen((value) => !value)}
          className="group flex h-7 w-full items-center gap-1.5 rounded-ctl px-1.5 text-left text-[11px] font-medium tracking-wide text-fg-faint hover:bg-white/[0.04] hover:text-zinc-200">
          <ChevronRight size={12} className={`transition-transform duration-200 ease-out-quint ${open ? "rotate-90" : ""}`} />
          <Tags size={13} className="text-fg-faint group-hover:text-fg-muted" /><span className="flex-1">标签</span>
        </button>
        {lib.tagPrefix && <button type="button" aria-label="清除标签筛选" onClick={() => lib.setTagPrefix(null)}
          className="grid size-6 shrink-0 place-items-center rounded-ctl text-sky-300 hover:bg-accent-soft hover:text-sky-100 active:scale-[.94]"><X size={13} /></button>}
      </div>
      <div id={id} hidden={!open} className="min-h-0 overflow-y-auto pt-0.5">
        <TagTree tags={lib.tags} active={lib.tagPrefix} onSelect={(path) => { onSelect(); lib.setTagPrefix(path); }} />
      </div>
    </section>
    </>
  );
}
