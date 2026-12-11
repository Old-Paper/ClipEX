// 职责：为排序、筛选和视图控件提供定位、边界与统一关闭行为。
// 输入：触发器标签、弹层内容及可选键盘焦点管理。
// 输出：视口内的弹层、外部点击关闭与 Esc 焦点归还。
import { ChevronDown } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";

export const POPUP_BUTTON = "flex h-7 min-w-7 shrink-0 items-center justify-center gap-1.5 whitespace-nowrap rounded-ctl px-2 text-[12px] text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.97] aria-expanded:bg-accent-soft aria-expanded:text-sky-100";

export function BrowsePopup({ label, children, name, menu = false, testId, caret = true }: {
  label: ReactNode; children: (close: () => void) => ReactNode; name: string; menu?: boolean; testId?: string; caret?: boolean;
}) {
  const id = useId();
  const anchor = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  function close() {
    setOpen(false);
    anchor.current?.focus();
  }
  useLayoutEffect(() => {
    const button = anchor.current;
    const popup = panel.current;
    if (!open || !button || !popup) return;
    function position() {
      const rect = button!.getBoundingClientRect();
      const lower = window.innerHeight - rect.bottom - 12;
      const upper = rect.top - 12;
      const above = lower < 200 && upper > lower;
      const width = Math.min(204, Math.max(0, window.innerWidth - 16));
      popup!.style.width = `${width}px`;
      popup!.style.maxHeight = `${Math.max(0, above ? upper : lower)}px`;
      popup!.style.left = `${Math.max(8, Math.min(rect.left, window.innerWidth - width - 8))}px`;
      popup!.style.top = above ? "auto" : `${rect.bottom + 4}px`;
      popup!.style.bottom = above ? `${window.innerHeight - rect.top + 4}px` : "auto";
    }
    function outside(event: PointerEvent) {
      if (event.target instanceof Node && !button!.contains(event.target) && !popup!.contains(event.target)) setOpen(false);
    }
    position();
    window.addEventListener("resize", position);
    document.addEventListener("pointerdown", outside, true);
    if (menu) popup.querySelector<HTMLElement>('[data-sort-current]')?.focus();
    return () => {
      window.removeEventListener("resize", position);
      document.removeEventListener("pointerdown", outside, true);
    };
  }, [open, menu]);

  return <div className="shrink-0" onKeyDown={(event) => {
    if (open && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    }
  }}>
    <button ref={anchor} type="button" className={`${POPUP_BUTTON} group${caret ? " pr-1.5" : ""}`} title={name} data-testid={testId} aria-expanded={open}
      aria-controls={open ? id : undefined} aria-haspopup={menu ? "menu" : undefined}
      onClick={() => setOpen(!open)} onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") event.stopPropagation();
        if (menu && !open && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
          event.preventDefault();
          event.stopPropagation();
          setOpen(true);
        }
      }}>{label}{caret && <ChevronDown size={12} aria-hidden="true"
        className="-ml-0.5 text-fg-faint transition-transform duration-200 ease-out-quint group-hover:text-fg-muted group-aria-expanded:rotate-180 group-aria-expanded:text-sky-300" />}</button>
    {open && <div id={id} ref={panel} data-browse-popup role={menu ? "menu" : "group"} aria-label={name}
      className="fixed z-50 overflow-y-auto rounded-card bg-ink-3 p-1 text-[12px] text-zinc-200 shadow-float"
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget) && event.relatedTarget !== anchor.current) setOpen(false);
      }}
      onKeyDown={(event) => {
        if (!menu || !["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
        const options = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('[role="menuitemradio"]'));
        const index = options.indexOf(event.target as HTMLElement);
        const next = event.key === "Home" ? 0 : event.key === "End" ? options.length - 1
          : (index + options.length + (event.key === "ArrowUp" ? -1 : 1)) % options.length;
        event.preventDefault();
        event.stopPropagation();
        options[next]?.focus();
      }}>{children(close)}</div>}
  </div>;
}
