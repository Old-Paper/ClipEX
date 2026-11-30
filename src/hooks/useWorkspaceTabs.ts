// 职责：管理活动库、挂载集合和全局查询范围的同步代数。
// 输入：最新根列表、选择/跨库操作、本地活动库偏好。
// 输出：渲染状态和可在事件中立即读取的作用域；切换时停止全部预览。
import { useCallback, useRef, useState } from "react";
import { nextWorkspaceScope, persistActiveRoot, readActiveRoot, resolveActiveRoot, type WorkspaceScope } from "../lib/workspaceTabs";
import { stopAllPreview } from "../preview/engine";
import type { RootInfo } from "../types/generated/RootInfo";

const INITIAL_SCOPE: WorkspaceScope = { activeRootId: null, crossSearch: false, scopeEpoch: 0 };

function rememberedRoot() {
  try { return readActiveRoot(window.localStorage); }
  catch { return null; }
}

export function useWorkspaceTabs(onRootChanged: () => void) {
  const [scope, setScope] = useState(INITIAL_SCOPE);
  const [roots, setRoots] = useState<RootInfo[]>([]);
  const current = useRef(INITIAL_SCOPE);
  const rootsRef = useRef<RootInfo[] | null>(null);
  const readScope = useCallback(() => current.current, []);
  const readRoots = useCallback(() => rootsRef.current ?? [], []);

  const transition = useCallback((rootId: string | null, crossSearch = false) => {
    const old = current.current;
    const next = nextWorkspaceScope(old, rootId, crossSearch);
    if (old === next) return;
    current.current = next;
    stopAllPreview();
    if (old.activeRootId !== next.activeRootId) {
      onRootChanged();
      try { persistActiveRoot(window.localStorage, next.activeRootId); }
      catch { /* Storage can be disabled; in-session switching still works. */ }
    }
    setScope(next);
  }, [onRootChanged]);

  const replaceRoots = useCallback((list: RootInfo[], activate?: string) => {
    const old = current.current;
    const previous = rootsRef.current;
    const preferred = activate ?? (previous === null ? rememberedRoot() : old.activeRootId);
    const next = resolveActiveRoot(list.map((item) => item.root_id), preferred);
    rootsRef.current = list;
    setRoots(list);
    const sameRoots = previous?.length === list.length && previous.every((root) =>
      list.some((item) => item.root_id === root.root_id));
    transition(next, old.crossSearch && sameRoots);
  }, [transition]);

  const activateRoot = useCallback((rootId: string) => {
    if (readRoots().some((root) => root.root_id === rootId)) transition(rootId);
  }, [readRoots, transition]);

  const setCrossSearch = useCallback((enabled: boolean) => {
    transition(readScope().activeRootId, enabled && readRoots().length >= 2);
  }, [readRoots, readScope, transition]);

  return { ...scope, roots, readRoots, readScope, replaceRoots, activateRoot, setCrossSearch };
}
