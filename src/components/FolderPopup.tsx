// 职责：在窄侧栏外展示可键盘操作、自动贴边的目录浮动菜单。
// 输入：触发坐标与项目列表（含禁用或危险操作提示）。
// 输出：动作选择和外侧按下、滚轮、失焦或 Escape 关闭。
import { Check } from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useRef, type KeyboardEvent, type ReactNode } from "react";
import { menuPosition } from "../lib/menuPosition";
import { cancelHover } from "../preview/engine";

export interface FolderPopupItem {
  label: string;
  testId?: string;
  icon?: ReactNode;
  groupStart?: boolean;
  keepOpen?: boolean;
  checked?: boolean;
  disabled?: boolean;
  danger?: boolean;
  /** Keyboard hint drawn by CSS (::after), so it never enters textContent. */
  shortcut?: string;
  run: () => void;
}

export function FolderPopup({ x, y, label, items, onClose }: {
  x: number;
  y: number;
  label: string;
  items: FolderPopupItem[];
  onClose: () => void;
}) {
  const menu = useRef<HTMLDivElement>(null);
  const latestClose = useRef(onClose);
  latestClose.current = onClose;

  useEffect(() => {
    cancelHover();
    const previous = document.activeElement;
    menu.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
    const close = () => latestClose.current();
    function outside(event: PointerEvent) {
      if (event.target instanceof Node && !menu.current?.contains(event.target)) close();
    }
    function wheel(event: WheelEvent) {
      if (!(event.target instanceof Node && menu.current?.contains(event.target))) close();
    }
    function escape(event: globalThis.KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      close();
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus();
    }
    window.addEventListener("pointerdown", outside);
    window.addEventListener("wheel", wheel, { passive: true });
    window.addEventListener("blur", close);
    window.addEventListener("resize", close);
    window.addEventListener("keydown", escape, true);
    return () => {
      window.removeEventListener("pointerdown", outside);
      window.removeEventListener("wheel", wheel);
      window.removeEventListener("blur", close);
      window.removeEventListener("resize", close);
      window.removeEventListener("keydown", escape, true);
    };
  }, []);

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    const buttons = [...(menu.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
    const index = buttons.findIndex((button) => button === document.activeElement);
    const last = buttons.length - 1;
    let next: number;
    if (event.key === "ArrowDown") next = index >= last ? 0 : index + 1;
    else if (event.key === "ArrowUp") next = index <= 0 ? last : index - 1;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = last;
    else return;
    event.preventDefault();
    event.stopPropagation();
    buttons[next]?.focus();
  }

  useLayoutEffect(() => {
    const node = menu.current;
    if (!node) return;
    node.style.left = `${menuPosition(x, node.offsetWidth, window.innerWidth)}px`;
    node.style.top = `${menuPosition(y, node.offsetHeight, window.innerHeight)}px`;
  }, [x, y, items]);
  const iconColumn = items.some((item) => item.icon);
  return (
    <div
      ref={menu}
      data-folder-popup
      className="folder-sidebar-popup"
      role="menu"
      aria-label={label}
      onKeyDown={navigate}
      onContextMenu={(e) => e.preventDefault()}
    >
      {items.map(({ label: text, testId, icon, checked, danger, disabled, run, keepOpen, groupStart, shortcut }) => (
        <Fragment key={text}>
        {groupStart && <hr className="mx-1 my-1 h-px border-0 bg-line" />}
        <button
          type="button"
          role={checked === undefined ? "menuitem" : "menuitemradio"}
          aria-checked={checked}
          data-testid={testId}
          data-danger={danger || undefined}
          data-shortcut={shortcut}
          disabled={disabled}
          onClick={() => { if (!keepOpen) onClose(); run(); }}
        >
          {iconColumn && <span className="folder-popup-icon" aria-hidden="true">{icon}</span>}
          <span className="min-w-0 flex-1">{text}</span>
          {checked !== undefined && <Check size={13} strokeWidth={2.4} className="folder-popup-check" aria-hidden="true" />}
        </button>
        </Fragment>
      ))}
    </div>
  );
}
