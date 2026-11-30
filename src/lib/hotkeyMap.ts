// 职责：集中定义素材区快捷键以及二维导航边界。
// 输入：键盘修饰键、输入焦点、当前行列位置。
// 输出：唯一动作名、目标索引与回收确认结果。
export const HOTKEY_MAP = {
  Escape: "escape", Backspace: "parent", F5: "refresh", F2: "rename", Enter: "open", " ": "preview", t: "tag",
  ArrowLeft: "navigate", ArrowRight: "navigate", ArrowUp: "navigate", ArrowDown: "navigate", Home: "navigate", End: "navigate",
  "Shift+ArrowLeft": "navigate", "Shift+ArrowRight": "navigate", "Shift+ArrowUp": "navigate", "Shift+ArrowDown": "navigate",
  "0": "rate", "1": "rate", "2": "rate", "3": "rate", "4": "rate", "5": "rate",
  "Ctrl+z": "undo", "Ctrl+Shift+z": "redo", "Ctrl+y": "redo", "Ctrl+a": "all", "Ctrl+f": "search", "Ctrl+e": "note",
  "Ctrl+c": "files", "Ctrl+Shift+c": "copyTags", "Ctrl+Shift+v": "pasteTags", "Ctrl+Alt+c": "path", "Ctrl+Enter": "reveal",
  Delete: "trash", "Shift+Delete": "noDelete",
} as const;
export type Hotkey = typeof HOTKEY_MAP[keyof typeof HOTKEY_MAP];
export function hotkey(event: Pick<KeyboardEvent, "key" | "ctrlKey" | "shiftKey" | "altKey" | "metaKey">, typing: boolean): Hotkey | undefined {
  if (event.metaKey || (typing && event.key !== "Escape")) return;
  const { key } = event;
  const chord = `${event.ctrlKey ? "Ctrl+" : ""}${event.altKey ? "Alt+" : ""}${event.shiftKey ? "Shift+" : ""}${key.length === 1 ? key.toLowerCase() : key}`;
  return Object.prototype.hasOwnProperty.call(HOTKEY_MAP, chord) ? HOTKEY_MAP[chord as keyof typeof HOTKEY_MAP] : undefined;
}

export function gridTarget(index: number, count: number, cols: number, key: string): number {
  if (!count) return -1;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  if (index < 0) return 0;
  if (key === "ArrowLeft" && cols > 1 && index % cols > 0) return index - 1;
  if (key === "ArrowRight" && cols > 1 && index % cols < cols - 1) return Math.min(index + 1, count - 1);
  if (key === "ArrowUp" && index >= cols) return index - cols;
  if (key === "ArrowDown" && Math.floor(index / cols) < Math.floor((count - 1) / cols)) return Math.min(count - 1, index + cols);
  return index;
}

export async function confirmTrash(action: Hotkey, count: number, confirm: (text: string) => boolean | Promise<boolean>, submit: () => Promise<unknown>) {
  if (action !== "trash" || count < 1 || !await confirm(`将 ${count} 项移入回收站？`)) return false;
  await submit();
  return true;
}
