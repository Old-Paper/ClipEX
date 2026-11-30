// 职责：接收 WebView 原生拖放，优先命中目录行，否则解析主画布当前目录。
// 输入：Tauri 物理像素坐标、目录行与当前库范围。
// 输出：目标高亮、释放提示和与 OLE／目录拖拽互斥的导入调用。
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { acquireDrag } from "../lib/dragLock";
import { folderLocation, folderRow } from "../lib/folderSidebar";
import { baseName } from "../lib/media";
import { notify } from "../lib/notice";
import { cancelHover } from "../preview/engine";
import type { Library } from "./useLibrary";

interface DropTarget {
  rootId: string;
  folderPath: string | null;
  absolutePath: string;
  name: string;
  onRow: boolean;
}

type LibraryDrop = Pick<Library, "rootId" | "folderRelPath" | "crossSearch" | "roots" | "importDrop">;

function findTarget(lib: LibraryDrop, position: { x: number; y: number }): DropTarget | null {
  const scale = window.devicePixelRatio || 1;
  const hit = document.elementFromPoint(position.x / scale, position.y / scale);
  const row = folderLocation(folderRow(hit));
  const inCanvas = hit?.closest("[data-import-workspace]");
  if (!row && (!inCanvas || lib.crossSearch)) return null;
  const rootId = row?.rootId ?? lib.rootId ?? (lib.roots.length === 1 ? lib.roots[0].root_id : null);
  const root = lib.roots.find((item) => item.root_id === rootId);
  if (!root) return null;
  const folderPath = row ? row.folderPath : lib.folderRelPath;
  const absolutePath = folderPath
    ? `${root.display_path.replace(/[\\/]+$/, "")}\\${folderPath.replaceAll("/", "\\")}`
    : root.display_path;
  return {
    rootId: root.root_id, folderPath, absolutePath,
    name: baseName(absolutePath.replace(/[\\/]+$/, "")) || absolutePath,
    onRow: row !== null,
  };
}

function describe(target: DropTarget | null): string {
  if (!target) return "释放以挂载目录；导入文件请先打开目标文件夹，或拖到左侧目录行";
  return target.onRow ? `释放以导入到：${target.name}` : `释放以导入到当前文件夹：${target.name}`;
}

export function useExternalDrop(lib: LibraryDrop, enabled = true) {
  const current = useRef(lib);
  current.current = lib;
  const [drop, setDrop] = useState<{ target: DropTarget | null } | null>(null);

  useEffect(() => {
    if (!enabled) { setDrop(null); return; }
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let release: (() => void) | null = null;
    const clear = () => {
      release?.();
      release = null;
      if (!disposed) setDrop(null);
    };
    getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (disposed) return;
      if (payload.type === "leave") {
        clear();
        return;
      }
      if (payload.type === "enter") {
        clear();
        if (!payload.paths.length) return;
        release = acquireDrag("external");
        if (release) cancelHover();
      }
      // Ignore late events and native echoes of our own OLE drag session.
      if (!release) return;
      const target = findTarget(current.current, payload.position);
      if (payload.type === "drop") {
        clear();
        if (payload.paths.length) void current.current.importDrop(payload.paths, target);
      } else {
        setDrop((previous) => previous && previous.target?.absolutePath === target?.absolutePath
          && previous.target?.onRow === target?.onRow ? previous : { target });
      }
    }).then((cleanup) => {
      if (disposed) cleanup();
      else unlisten = cleanup;
    }).catch((error: unknown) => {
      if (!disposed) notify(`无法监听系统文件拖放：${errorText(error)}`, "error");
    });

    return () => {
      disposed = true;
      clear();
      unlisten?.();
    };
  }, [enabled]);

  return { target: enabled ? drop?.target ?? null : null, hint: enabled && drop ? describe(drop.target) : null };
}
