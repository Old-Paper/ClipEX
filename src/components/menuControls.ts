// 职责：集中声明弹层内菜单行、原生复选/单选框、数字输入与计数徽标的类名配方。
// 输入：theme.css 的 ink/line/sky token 与 ease-spring 曲线。
// 输出：只含字符串常量；控件仍是原生 input，保留键盘、读屏与冒烟脚本的坐标点击。
export const MENU_ROW = "flex h-7 cursor-pointer items-center gap-2.5 rounded-[5px] px-2 text-[12px] text-zinc-300 hover:bg-white/[0.07] hover:text-zinc-100";

export const MENU_HEADING = "px-2 pb-1 pt-1 text-[11px] font-medium tracking-wide text-fg-faint";

export const NATIVE_RADIO = "relative size-3.5 shrink-0 cursor-pointer appearance-none rounded-full border border-line-hover bg-ink-0 checked:border-sky-400 before:absolute before:inset-[3px] before:rounded-full before:bg-sky-400 before:scale-0 before:transition-[scale] before:duration-200 before:ease-spring checked:before:scale-100";

export const NATIVE_CHECK = "relative size-3.5 shrink-0 cursor-pointer appearance-none rounded-[4px] border border-line-hover bg-ink-0 checked:border-sky-500 checked:bg-sky-500 before:absolute before:left-[4px] before:top-[1px] before:h-[7px] before:w-[4px] before:rotate-45 before:border-b-2 before:border-r-2 before:border-white before:scale-0 before:transition-[scale] before:duration-200 before:ease-spring checked:before:scale-100";

export const FIELD = "h-7 min-w-0 rounded-ctl border border-line-strong bg-ink-0 px-2 text-[12px] text-zinc-100 outline-none focus:border-sky-400/60 focus:shadow-[0_0_0_3px_var(--color-accent-soft)] aria-invalid:border-amber-400/60";

export const COUNT_BADGE = "min-w-4 rounded-full bg-sky-400/20 px-1 text-center text-[10px] leading-4 tabular-nums text-sky-100";
