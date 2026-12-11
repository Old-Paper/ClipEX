// 职责：底栏「快捷键」按钮及速查面板，集中展示键盘与鼠标操作；Ctrl+Alt+K（Pr 键盘快捷键）开关面板。
// 输入：静态快捷键清单（与 lib/hotkeyMap.ts、lib/panelHotkeys.ts、searchMode.ts、zoom.ts 的行为一致）。
// 输出：非模态浮层；Esc、外侧点击或再次点击按钮关闭，关闭后焦点回到按钮。
import { Keyboard, X } from "lucide-react";
import { Fragment, useEffect, useId, useRef, useState } from "react";
import { hasBlockingPanel } from "../lib/folderSidebar";
import { hasTypingFocus } from "../lib/hotkeyProtection";
import { panelHotkey } from "../lib/panelHotkeys";

type Row = { label: string; keys: string[][] };
const GROUPS: { title: string; rows: Row[] }[] = [
  { title: "浏览与选择", rows: [
    { label: "移动选择", keys: [["方向键"]] },
    { label: "扩展选择", keys: [["Shift", "方向键"]] },
    { label: "首项 / 末项", keys: [["Home"], ["End"]] },
    { label: "全选", keys: [["Ctrl", "A"]] },
    { label: "返回上级文件夹", keys: [["Backspace"]] },
    { label: "刷新", keys: [["F5"]] },
    { label: "取消多选", keys: [["Esc"]] },
  ] },
  { title: "视图（同 Pr 项目面板）", rows: [
    { label: "列表视图", keys: [["Ctrl", "PageUp"]] },
    { label: "图标视图", keys: [["Ctrl", "PageDown"]] },
    { label: "缩略图放大 / 缩小", keys: [["Shift", "]"], ["Shift", "["]] },
    { label: "网格缩放", keys: [["Ctrl", "滚轮"], ["Ctrl", "+ / −"]] },
    { label: "最大化素材区", keys: [["`"]] },
    { label: "快速跳转 / 命令面板", keys: [["Ctrl", "K"]] },
    { label: "快捷键速查", keys: [["Ctrl", "Alt", "K"]] },
  ] },
  { title: "快速查看", rows: [
    { label: "打开", keys: [["空格"], ["Enter"]] },
    { label: "关闭", keys: [["空格"], ["Esc"]] },
    { label: "上一个 / 下一个", keys: [["←"], ["→"]] },
    { label: "评分 / 打标签", keys: [["0–5"], ["T"]] },
    { label: "播放 / 加速（同 Pr）", keys: [["L"]] },
    { label: "暂停", keys: [["K"]] },
    { label: "后退 5 秒", keys: [["J"]] },
    { label: "片头 / 片尾", keys: [["Home"], ["End"]] },
    { label: "缩放画面", keys: [["Ctrl", "滚轮"], ["Ctrl", "+ / −"]] },
    { label: "复位缩放", keys: [["Ctrl", "0"], ["双击"]] },
    { label: "试听音量（指向喇叭）", keys: [["滚轮"]] },
  ] },
  { title: "整理", rows: [
    { label: "导入文件", keys: [["Ctrl", "I"]] },
    { label: "新建文件夹", keys: [["Ctrl", "/"]] },
    { label: "重命名", keys: [["F2"]] },
    { label: "评分", keys: [["0–5"]] },
    { label: "打标签", keys: [["T"]] },
    { label: "编辑备注", keys: [["Ctrl", "E"]] },
    { label: "撤销", keys: [["Ctrl", "Z"]] },
    { label: "重做", keys: [["Ctrl", "Shift", "Z"], ["Ctrl", "Y"]] },
    { label: "移入回收站", keys: [["Delete"]] },
  ] },
  { title: "文件与剪贴板", rows: [
    { label: "复制文件", keys: [["Ctrl", "C"]] },
    { label: "复制路径", keys: [["Ctrl", "Alt", "C"]] },
    { label: "复制标签", keys: [["Ctrl", "Shift", "C"]] },
    { label: "粘贴标签", keys: [["Ctrl", "Shift", "V"]] },
    { label: "在文件夹中显示", keys: [["Ctrl", "Enter"]] },
  ] },
  { title: "搜索", rows: [
    { label: "聚焦搜索框", keys: [["Ctrl", "F"]] },
    { label: "立即本地搜索", keys: [["Enter"]] },
    { label: "AI 语义搜索", keys: [["Ctrl", "Enter"]] },
    { label: "清空 / 离开搜索框", keys: [["Esc"]] },
  ] },
  { title: "鼠标", rows: [
    { label: "加选 / 取消", keys: [["Ctrl", "单击"]] },
    { label: "连续选择", keys: [["Shift", "单击"]] },
    { label: "框选", keys: [["拖动空白处"]] },
    { label: "强制全量重扫", keys: [["Ctrl", "单击重扫"]] },
  ] },
];

const KEYCAP = "inline-flex h-5 min-w-5 items-center justify-center whitespace-nowrap rounded-[4px] border border-b-2 border-line-strong bg-ink-3 px-1.5 text-[10.5px] font-medium leading-none text-zinc-200";

function Keys({ keys }: { keys: string[][] }) {
  return <span className="flex shrink-0 items-center gap-1">
    {keys.map((combo, index) => <Fragment key={combo.join("+")}>
      {index > 0 && <span className="px-0.5 text-[10px] text-fg-faint">/</span>}
      {combo.map((key, at) => <Fragment key={key}>
        {at > 0 && <span className="text-[10px] text-fg-faint">+</span>}
        <kbd className={KEYCAP}>{key}</kbd>
      </Fragment>)}
    </Fragment>)}
  </span>;
}

export function ShortcutSheet() {
  const [open, setOpen] = useState(false);
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!open) return;
    panel.current?.focus();
    const close = () => { setOpen(false); button.current?.focus(); };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing) return;
      event.preventDefault();
      event.stopPropagation();
      close();
    };
    const outside = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!panel.current?.contains(target) && !button.current?.contains(target)) setOpen(false);
    };
    document.addEventListener("keydown", escape, true);
    document.addEventListener("pointerdown", outside, true);
    return () => {
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("pointerdown", outside, true);
    };
  }, [open]);
  useEffect(() => {
    const toggle = (event: KeyboardEvent) => {
      if (panelHotkey(event) !== "shortcuts" || event.defaultPrevented || event.isComposing || event.repeat) return;
      if (!button.current?.offsetParent || hasTypingFocus(event.target, document.activeElement) || hasBlockingPanel()) return;
      event.preventDefault();
      setOpen((value) => !value);
    };
    window.addEventListener("keydown", toggle);
    return () => window.removeEventListener("keydown", toggle);
  }, []);

  return <>
    <button ref={button} type="button" aria-expanded={open} aria-controls={open ? id : undefined} data-shortcut-sheet-toggle
      onClick={() => setOpen(!open)} title="快捷键速查（Ctrl+Alt+K）"
      className="flex h-5 shrink-0 items-center gap-1 rounded-[4px] px-1.5 text-[11px] text-fg-faint hover:bg-white/[0.06] hover:text-zinc-200 aria-expanded:bg-accent-soft aria-expanded:text-sky-100">
      <Keyboard size={12} aria-hidden="true" />快捷键
    </button>
    {open && <section ref={panel} id={id} tabIndex={-1} aria-label="键盘与鼠标快捷操作" data-shortcut-sheet
      className="fixed bottom-8 right-3 z-50 max-h-[calc(100vh-7rem)] w-[min(600px,calc(100vw-24px))] animate-pop-up overflow-y-auto rounded-dialog border border-line-strong bg-ink-2 p-4 shadow-dialog outline-none">
      <header className="mb-3 flex items-center justify-between">
        <h2 className="text-[13px] font-semibold text-zinc-100">快捷操作</h2>
        <button type="button" aria-label="关闭快捷操作" onClick={() => { setOpen(false); button.current?.focus(); }}
          className="grid size-6 place-items-center rounded-ctl text-fg-muted hover:bg-white/[0.07] hover:text-zinc-100">
          <X size={13} aria-hidden="true" />
        </button>
      </header>
      <div className="grid gap-x-6 gap-y-4 sm:grid-cols-2">
        {GROUPS.map((group) => <div key={group.title}>
          <h3 className="mb-1 text-[11px] font-medium tracking-wide text-fg-faint">{group.title}</h3>
          <dl className="grid">
            {group.rows.map((row) => <div key={row.label} className="flex min-h-7 items-center justify-between gap-3 border-b border-line/60 last:border-0">
              <dt className="min-w-0 truncate text-[12px] text-zinc-300">{row.label}</dt>
              <dd><Keys keys={row.keys} /></dd>
            </div>)}
          </dl>
        </div>)}
      </div>
    </section>}
  </>;
}
