// 职责：显示基础色板、当前主色、容差与存量补提入口。
// 输入：库的 LAB 条件、容差和补提动作。
// 输出：可退出的非模态弹窗及相应查询变更。
import { ChevronDown, Palette, X } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import type { Library } from "../hooks/useLibrary";
import { COLOR_PRESETS, labToHex } from "../lib/labColor";

export function ColorFilter({ lib }: { lib: Library }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const active = lib.colorLab;
  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (e.target instanceof Node && !root.current?.contains(e.target)) setOpen(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      trigger.current?.focus();
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", escape, true);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", escape, true);
    };
  }, [open]);

  return (
    <div ref={root} className="relative">
      <button ref={trigger} type="button" aria-label="颜色筛选" aria-expanded={open} onClick={() => setOpen(!open)}
        className={`group flex h-7 items-center gap-1.5 whitespace-nowrap rounded-ctl pl-2 pr-1.5 text-[12px] hover:bg-white/[0.06] hover:text-zinc-100 aria-expanded:bg-white/[0.06] ${active ? "bg-accent-soft text-sky-100" : "text-zinc-300"}`}>
        {active ? <span className="size-3 animate-pop-in rounded-full ring-1 ring-white/30" style={{ background: labToHex(active) }} /> : <Palette size={13} className="text-fg-muted" />}
        主色
        <ChevronDown size={12} aria-hidden="true" className="-ml-0.5 text-fg-faint transition-transform duration-200 ease-out-quint group-hover:text-fg-muted group-aria-expanded:rotate-180" />
      </button>
      {open && (
        <section aria-label="主色筛选" data-testid="color-filter-popup"
          className="absolute right-0 top-full z-40 mt-1.5 w-56 origin-top-right rounded-card bg-ink-3 p-3 text-[12px] shadow-float">
          <div className="grid grid-cols-6 gap-2">
            {COLOR_PRESETS.map(({ label, hex, lab }) => {
              const chosen = active?.l === lab.l && active.a === lab.a && active.b === lab.b;
              return <button key={hex} type="button" aria-pressed={chosen} title={label} aria-label={label}
                onClick={() => lib.setColorLab(chosen ? null : lab)} style={{ background: hex }}
                className={`size-6 rounded-full shadow-[inset_0_1px_0_rgb(255_255_255/.28),inset_0_-2px_4px_rgb(0_0_0/.22)] ring-1 transition-[scale,box-shadow,filter] duration-200 ease-spring hover:scale-110 hover:saturate-100 active:scale-95 ${chosen ? "scale-110 ring-2 ring-sky-300 ring-offset-2 ring-offset-ink-3" : "ring-black/30 saturate-[.82] hover:ring-white/50"}`} />;
            })}
          </div>
          <label className="mt-3.5 grid gap-1.5 text-fg-muted">
            <span className="flex justify-between text-[11px]">容差 <span className="tabular-nums text-zinc-200">{lib.colorTolerance}</span></span>
            <input type="range" min={10} max={60} value={lib.colorTolerance} aria-label="颜色容差"
              style={{ "--range-fill": `${((lib.colorTolerance - 10) / 50) * 100}%` } as CSSProperties}
              onChange={(e) => lib.setColorTolerance(Number(e.currentTarget.value))} className="clipex-range w-full" />
          </label>
          <div className="mt-2.5 grid gap-px border-t border-line pt-2">
            {active && (
              <button type="button" onClick={() => lib.setColorLab(null)} className="flex h-7 items-center gap-1.5 rounded-[5px] px-1.5 text-sky-300 hover:bg-white/[0.06] hover:text-sky-100">
                <X size={12} /> 清除当前主色
              </button>
            )}
            <button type="button" onClick={() => void lib.backfillColors()} disabled={lib.backfillingColors}
              className="flex h-7 w-full items-center rounded-[5px] px-1.5 text-left text-fg-muted hover:bg-white/[0.06] hover:text-zinc-100 disabled:opacity-50">
              {lib.backfillingColors ? "正在补提…" : "补提存量主色"}
            </button>
          </div>
        </section>
      )}
    </div>
  );
}
