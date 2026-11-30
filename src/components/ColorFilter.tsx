// 职责：显示基础色板、当前主色、容差与存量补提入口。
// 输入：库的 LAB 条件、容差和补提动作。
// 输出：可退出的非模态弹窗及相应查询变更。
import { Palette, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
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
        className={`flex h-7 items-center gap-1 whitespace-nowrap rounded border border-white/[0.07] px-1.5 text-[11px] hover:bg-white/[0.06] ${active ? "bg-sky-500/15 text-sky-100" : "text-zinc-400"}`}>
        {active ? <span className="size-3 rounded-full ring-1 ring-white/25" style={{ background: labToHex(active) }} /> : <Palette size={12} />}
        主色
      </button>
      {open && (
        <section aria-label="主色筛选" data-testid="color-filter-popup"
          className="absolute right-0 top-full z-40 mt-1 w-48 rounded border border-white/10 bg-[#232328] p-2.5 text-[11px] shadow-xl">
          <div className="grid grid-cols-6 gap-2">
            {COLOR_PRESETS.map(({ label, hex, lab }) => {
              const chosen = active?.l === lab.l && active.a === lab.a && active.b === lab.b;
              return <button key={hex} type="button" aria-pressed={chosen} title={label} aria-label={label}
                onClick={() => lib.setColorLab(chosen ? null : lab)} style={{ background: hex }}
                className={`size-5 rounded-full ring-1 ${chosen ? "ring-2 ring-sky-300 ring-offset-2 ring-offset-[#232328]" : "ring-white/20 hover:ring-white/70"}`} />;
            })}
          </div>
          <label className="mt-3 grid gap-1 text-zinc-400">
            <span className="flex justify-between">容差 <span>{lib.colorTolerance}</span></span>
            <input type="range" min={10} max={60} value={lib.colorTolerance} aria-label="颜色容差"
              onChange={(e) => lib.setColorTolerance(Number(e.currentTarget.value))} className="h-2 w-full accent-sky-400" />
          </label>
          {active && (
            <button type="button" onClick={() => lib.setColorLab(null)} className="mt-2 flex items-center gap-1 text-sky-300 hover:text-sky-100">
              <X size={12} /> 清除当前主色
            </button>
          )}
          <button type="button" onClick={() => void lib.backfillColors()} disabled={lib.backfillingColors}
            className="mt-2 w-full border-t border-white/[0.08] pt-2 text-left text-zinc-400 hover:text-zinc-100 disabled:opacity-50">
            {lib.backfillingColors ? "正在补提…" : "补提存量主色"}
          </button>
        </section>
      )}
    </div>
  );
}
