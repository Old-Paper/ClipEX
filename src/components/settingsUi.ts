// 职责：集中设置页、回收站与确认框共用的 Tailwind 类名配方（审核包 3.1 节），保证各界面面外观一致。
// 输入：theme.css 的 ink / line / fg / accent token 与 motion.css 的缓动曲线。
// 输出：纯字符串常量（按钮、输入框、开关、单选、分组面板、行布局、提示条），不含任何行为。

const base = "inline-flex max-w-full items-center justify-center gap-1.5 rounded-ctl text-[12px] active:scale-[.97] disabled:cursor-not-allowed disabled:opacity-40 disabled:active:scale-100";
const md = "min-h-8 px-3 py-1";
const sm = "min-h-7 px-2.5 py-0.5";
const primaryTone = "bg-sky-500 font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400";
const dangerTone = "bg-red-500/90 font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.14)] hover:bg-red-500";
const outlineTone = "border border-line-strong bg-white/[0.03] text-zinc-200 hover:border-line-hover hover:bg-white/[0.06] hover:text-zinc-50";

/** 主操作：蔚蓝实底，顶部 1px 内高光。 */
export const btnPrimary = `${base} ${md} ${primaryTone}`;
/** 危险操作：同主按钮，换红色底。 */
export const btnDanger = `${base} ${md} ${dangerTone}`;
/** 描边次级操作。 */
export const btnOutline = `${base} ${md} ${outlineTone}`;
/** 紧凑描边按钮（卡片内、列表行内）。 */
export const btnOutlineSm = `${base} ${sm} ${outlineTone}`;
/** 紧凑的危险文字按钮：平时只有红字，悬停出现淡红底。 */
export const btnDangerSm = `${base} ${sm} text-red-300 hover:bg-red-500/[0.12] hover:text-red-200`;
/** 紧凑的蔚蓝描边按钮：恢复等建设性行内操作。 */
export const btnAccentSm = `${base} ${sm} border border-sky-400/25 bg-sky-400/[0.06] text-sky-200 hover:border-sky-400/45 hover:bg-sky-400/[0.12]`;
/** 无底色文字按钮。 */
export const btnGhost = "inline-flex h-7 items-center gap-1.5 rounded-ctl px-2.5 text-[12px] text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100 disabled:cursor-not-allowed disabled:opacity-40";
/** 方形图标按钮。 */
export const iconButton = "grid size-7 shrink-0 place-items-center rounded-ctl text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94] disabled:cursor-not-allowed disabled:opacity-40";

/** 单行输入框与下拉框。 */
export const field = "h-8 min-w-0 rounded-ctl border border-line-strong bg-ink-0 px-2.5 text-[12px] text-zinc-100 outline-none hover:border-line-hover focus:border-sky-400/60 focus:shadow-[0_0_0_3px_var(--color-accent-soft)] read-only:text-fg-muted disabled:cursor-not-allowed disabled:opacity-50";
/** 字段上方的小标签。 */
export const fieldLabel = "block text-[11px] font-medium text-fg-muted";

/** 原生复选框外观改成开关：拨片用 ease-spring 回弹；仍是可点击的 input[type=checkbox]。 */
export const switchInput = "relative h-4 w-7 shrink-0 cursor-pointer appearance-none rounded-full bg-white/15 hover:bg-white/25 checked:bg-sky-500 checked:hover:bg-sky-400 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400 disabled:cursor-not-allowed disabled:opacity-40 before:absolute before:left-0.5 before:top-0.5 before:size-3 before:rounded-full before:bg-white before:shadow-[0_1px_2px_rgb(0_0_0/.45)] before:transition-[translate] before:duration-200 before:ease-spring checked:before:translate-x-3";
/** 原生单选框：描边圆点，选中后加粗为蔚蓝环。 */
export const radioInput = "size-3.5 shrink-0 cursor-pointer appearance-none rounded-full border border-white/25 bg-ink-0 transition-[border-width,border-color] duration-200 ease-spring checked:border-[4px] checked:border-sky-400 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400 disabled:opacity-40";
/** 列表多选用的原生复选框。 */
export const checkInput = "size-3.5 shrink-0 cursor-pointer accent-sky-500";

/** 设置页滚动主体。 */
export const tabBody = "min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4";
/** 对话框 / 设置页底栏：操作右对齐。 */
export const footerBar = "flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-line bg-ink-1/50 px-5 py-3";
/** 分组面板。 */
export const panel = "min-w-0 rounded-card border border-line bg-ink-1/60";
/** 带内边距的分组卡片（标题 + 内容）。 */
export const card = `${panel} space-y-2.5 p-3.5`;
/** 卡片标题。 */
export const cardTitle = "text-[13px] font-medium text-zinc-100";
/** 面板外的弱分组标题。 */
export const groupTitle = "mb-1.5 px-0.5 text-[11px] font-medium tracking-wide text-fg-faint";
/** 面板内一行：左侧文案，右侧控件。 */
export const row = "flex min-w-0 items-center justify-between gap-4 px-3.5 py-2.5";
/** 行内说明文字。 */
export const hint = "text-[11px] leading-relaxed text-fg-muted";

/** 琥珀色提醒框。 */
export const warnBox = "rounded-ctl border border-amber-400/20 bg-amber-400/[0.06] px-3 py-2 leading-relaxed text-amber-200/90";
/** 可选中的卡片（单选组的外层 label）。 */
export const choiceCard = "flex cursor-pointer items-start gap-2.5 rounded-card border border-line bg-ink-1/60 px-3 py-2.5 hover:border-line-hover has-[:checked]:border-sky-400/45 has-[:checked]:bg-accent-soft";
