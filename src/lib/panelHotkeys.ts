// 职责：定义参照 Adobe Premiere Pro 默认键位的面板级与快速查看走带快捷键。
// 输入：键盘事件的 code、key 与修饰键；当前播放倍速。
// 输出：唯一动作名与下一档倍速；纯函数，不触碰 DOM，供钩子与离线测试共用。
export type PanelHotkey = "listView" | "gridView" | "thumbLarger" | "thumbSmaller" | "import" | "newFolder" | "maximize" | "shortcuts";
export type TransportKey = "back" | "pause" | "forward" | "start" | "end";
type KeyInput = Pick<KeyboardEvent, "code" | "key" | "ctrlKey" | "shiftKey" | "altKey" | "metaKey">;

/** Pr 项目面板：Ctrl+PageUp 列表视图、Ctrl+PageDown 图标视图、Shift+] / Shift+[ 缩略图大小、Ctrl+I 导入、
 * Ctrl+/ 新建素材箱、` 最大化面板、Ctrl+Alt+K 键盘快捷键。按物理键位匹配，不受输入法与键盘布局影响。 */
export const PANEL_HOTKEYS: Readonly<Record<string, PanelHotkey>> = {
  "Ctrl+PageUp": "listView",
  "Ctrl+PageDown": "gridView",
  "Shift+BracketRight": "thumbLarger",
  "Shift+BracketLeft": "thumbSmaller",
  "Ctrl+KeyI": "import",
  "Ctrl+Slash": "newFolder",
  Backquote: "maximize",
  "Ctrl+Alt+KeyK": "shortcuts",
};

/** Pr 源监视器：J / K / L 走带，Home / End 跳到片头片尾。 */
export const TRANSPORT_KEYS: Readonly<Record<string, TransportKey>> = {
  KeyJ: "back", KeyK: "pause", KeyL: "forward", Home: "start", End: "end",
};

export const SHUTTLE_RATES = [1, 2, 4] as const;
export const SHUTTLE_BACK_MS = 5000;

function chord(event: KeyInput): string {
  return `${event.ctrlKey ? "Ctrl+" : ""}${event.altKey ? "Alt+" : ""}${event.shiftKey ? "Shift+" : ""}${event.code}`;
}

export function panelHotkey(event: KeyInput): PanelHotkey | undefined {
  if (event.metaKey) return;
  const name = chord(event);
  return Object.prototype.hasOwnProperty.call(PANEL_HOTKEYS, name) ? PANEL_HOTKEYS[name] : undefined;
}

export function transportKey(event: KeyInput): TransportKey | undefined {
  if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
  return Object.prototype.hasOwnProperty.call(TRANSPORT_KEYS, event.code) ? TRANSPORT_KEYS[event.code] : undefined;
}

/** 连按 L 逐档加速，到最高档后保持。 */
export function nextShuttleRate(rate: number): number {
  return SHUTTLE_RATES.find((step) => step > rate) ?? SHUTTLE_RATES[SHUTTLE_RATES.length - 1];
}
