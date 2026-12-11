// 职责：在命令栏挂载 Pr 风格的面板快捷键：视图切换、缩略图大小、导入、新建文件夹与最大化素材区。
// 输入：命令栏持有的浏览偏好、缩略图尺寸、检查器开关及命令栏根节点（判断当前是否可见）。
// 输出：调用既有回调或点击既有按钮，不新增 IPC；最大化状态写到根元素的 data-browse-maximized。
import { useEffect, useRef, useState, type RefObject } from "react";
import type { BrowsePreferences } from "../lib/browsePreferences";
import { getDragOwner } from "../lib/dragLock";
import { hasBlockingPanel } from "../lib/folderSidebar";
import { hasTypingFocus, watchHotkeyComposition } from "../lib/hotkeyProtection";
import { notify } from "../lib/notice";
import { panelHotkey } from "../lib/panelHotkeys";
import { GRID_SIZE, gridSize } from "../lib/zoom";
import { getPreview } from "../preview/store";

interface Options {
  header: RefObject<HTMLElement | null>;
  preferences: BrowsePreferences;
  onPreferences: (value: BrowsePreferences) => void;
  thumbSize: number;
  onThumbSize: (value: number) => void;
  inspectorOpen: boolean;
  onToggleInspector: () => void;
}

const FLOATING = '[role="menu"], [data-browse-popup], [data-testid="color-filter-popup"], [data-folder-popup]';
const MAXIMIZED = "data-browse-maximized";

function clickEnabled(selector: string): boolean {
  const button = document.querySelector<HTMLButtonElement>(selector);
  if (!button || button.disabled) return false;
  button.click();
  return true;
}

export function usePanelHotkeys(options: Options): boolean {
  const current = useRef(options);
  current.current = options;
  const [maximized, setMaximized] = useState(false);
  const state = useRef({ maximized, restoreInspector: false });
  state.current.maximized = maximized;

  useEffect(() => {
    document.documentElement.toggleAttribute(MAXIMIZED, maximized);
    return () => document.documentElement.removeAttribute(MAXIMIZED);
  }, [maximized]);

  useEffect(() => {
    const composition = watchHotkeyComposition(window);
    const restore = () => {
      const o = current.current;
      setMaximized(false);
      if (state.current.restoreInspector && !o.inspectorOpen) o.onToggleInspector();
      state.current.restoreInspector = false;
    };
    const onKey = (e: KeyboardEvent) => {
      const action = panelHotkey(e);
      if (!action || action === "shortcuts" || e.defaultPrevented || composition.isComposing(e) || getDragOwner()) return;
      const o = current.current;
      if (!o.header.current?.offsetParent || hasTypingFocus(e.target, document.activeElement)) return;
      if (getPreview().mode === "quicklook" || hasBlockingPanel() || document.querySelector(FLOATING)) return;
      const grid = document.querySelector('[data-asset-layout="grid"]');
      const browsing = !!document.querySelector("[data-asset-layout]");
      if ((action === "thumbLarger" || action === "thumbSmaller") && (!grid || o.preferences.layout !== "grid")) return;
      if ((action === "listView" || action === "gridView") && !browsing) return;
      e.preventDefault();
      if (e.repeat && action !== "thumbLarger" && action !== "thumbSmaller") return;
      switch (action) {
        case "listView": case "gridView": {
          const layout = action === "listView" ? "list" : "grid";
          if (o.preferences.layout !== layout) o.onPreferences({ ...o.preferences, layout });
          break;
        }
        case "thumbLarger": case "thumbSmaller":
          o.onThumbSize(gridSize(o.thumbSize + (action === "thumbLarger" ? 1 : -1) * GRID_SIZE.keyStep));
          break;
        case "import":
          if (!clickEnabled('[data-testid="import-files"]')) notify("先打开目标库或目录，再导入文件。", "info", 2000);
          break;
        case "newFolder":
          if (state.current.maximized) restore();
          requestAnimationFrame(() => {
            if (!clickEnabled('[data-testid="folder-create"]')) notify("请先在侧栏选择文件夹，再新建子文件夹。", "info", 2000);
          });
          break;
        case "maximize":
          if (state.current.maximized) { restore(); break; }
          state.current.restoreInspector = o.inspectorOpen;
          if (o.inspectorOpen) o.onToggleInspector();
          setMaximized(true);
          notify("素材区已最大化，再按 ` 还原侧栏与检查器。", "info", 2200);
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      composition.dispose();
      window.removeEventListener("keydown", onKey);
    };
  }, []);
  return maximized;
}
