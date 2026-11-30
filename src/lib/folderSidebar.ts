// 职责：定义目录侧栏动作契约，并解析可命中的目录行。
// 输入：挂载根标识、相对目录路径及 DOM 数据属性。
// 输出：界面位置、排序模式、目录动作和本地名称检查结果。
export interface FolderLocation {
  rootId: string;
  folderPath: string | null;
}

export type FolderSort = "manual" | "name" | "count";
export type FolderEdge = "before" | "after";

export interface FolderActions {
  create: (parent: FolderLocation, name: string) => Promise<unknown>;
  rename: (source: FolderLocation, name: string) => Promise<unknown>;
  move: (source: FolderLocation, destination: FolderLocation) => Promise<unknown>;
  reorder: (source: FolderLocation, target: FolderLocation, edge: FolderEdge) => Promise<unknown>;
  trash: (source: FolderLocation) => Promise<unknown>;
  reveal: (source: FolderLocation) => Promise<unknown>;
}

export function folderLocation(row: HTMLElement | null): FolderLocation | null {
  if (!row?.dataset.dropRootId || row.dataset.folderPath === undefined) return null;
  return { rootId: row.dataset.dropRootId, folderPath: row.dataset.folderPath || null };
}

export function folderRow(target: EventTarget | null): HTMLElement | null {
  return target instanceof Element ? target.closest<HTMLElement>("[data-drop-root-id][data-folder-path]") : null;
}

export function sameFolder(a: FolderLocation | null, b: FolderLocation | null): boolean {
  return a !== null && b !== null && a.rootId === b.rootId && a.folderPath === b.folderPath;
}

export function parentPath(path: string): string | null {
  const index = path.lastIndexOf("/");
  return index === -1 ? null : path.slice(0, index);
}

export function invalidFolderName(name: string): string | null {
  if (!name.trim()) return "请输入文件夹名称";
  if (name.startsWith(".")) return "文件夹名称不能以句点开头";
  if (/[. ]$/.test(name) || /[<>:"/\\|?*]/.test(name) || /\p{Cc}/u.test(name)) {
    return "文件夹名称含有非法字符，或以空格、句点结尾";
  }
  const stem = name.split(".", 1)[0]?.trimEnd() ?? "";
  if (/^(?:con|prn|aux|nul|conin\$|conout\$|(?:com|lpt)[1-9¹²³])$/i.test(stem)
    || /^(?:\$recycle\.bin|system volume information)$/i.test(name)) return "不能使用 Windows 保留名称";
  if (name.length > 255) return "文件夹名称最多可用 255 个 UTF-16 码元";
  return null;
}

export function composingKey(event: { isComposing: boolean; keyCode: number }): boolean {
  return event.isComposing || event.keyCode === 229;
}

export function hasBlockingPanel(): boolean {
  return !!document.querySelector('[role="dialog"][aria-modal="true"], dialog[open], [data-folder-popup]');
}

export const DEFAULT_TAG_RATIO = 0.32;
export function tagHeight(height: number, ratio: number) {
  const available = Math.max(0, height - 8);
  const min = Math.min(100, available / 2);
  return Math.min(available - min, Math.max(min, available * ratio));
}
