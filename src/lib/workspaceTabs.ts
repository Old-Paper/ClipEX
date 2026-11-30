// 职责：定义本地和素材网标签契约、当前库回退和作用域代数。
// 输入：可用根 ID、激活偏好与用户搜索范围。
// 输出：纯状态转换及对旧作用域响应的判断；不访问 DOM 或 IPC。

export type WorkspaceTab = { area: "local"; rootId: string }
  | { area: "online"; id: string; kind: "placeholder" };
export type OnlineWorkspaceTab = Extract<WorkspaceTab, { area: "online" }>;
export const ONLINE_WORKSPACE_TABS: readonly OnlineWorkspaceTab[] = [
  { area: "online", id: "online-placeholder", kind: "placeholder" },
];
export const ACTIVE_ROOT_KEY = "clipex.workspace.activeRootId";

export interface WorkspaceScope {
  activeRootId: string | null;
  crossSearch: boolean;
  scopeEpoch: number;
}

export type ScopeReader = () => WorkspaceScope;

export function resolveActiveRoot(rootIds: readonly string[], preferred: string | null): string | null {
  return preferred !== null && rootIds.includes(preferred) ? preferred : rootIds[0] ?? null;
}

export function nextWorkspaceScope(
  current: WorkspaceScope, activeRootId: string | null, crossSearch = false,
): WorkspaceScope {
  const across = activeRootId !== null && activeRootId === current.activeRootId && crossSearch;
  if (activeRootId === current.activeRootId && across === current.crossSearch) return current;
  return { activeRootId, crossSearch: across, scopeEpoch: current.scopeEpoch + 1 };
}

export function isCurrentScope(readScope: ScopeReader, scopeEpoch: number): boolean {
  return readScope().scopeEpoch === scopeEpoch;
}

export function readActiveRoot(storage: Pick<Storage, "getItem">): string | null {
  return storage.getItem(ACTIVE_ROOT_KEY);
}

export function persistActiveRoot(storage: Pick<Storage, "setItem" | "removeItem">, id: string | null) {
  if (id === null) storage.removeItem(ACTIVE_ROOT_KEY);
  else storage.setItem(ACTIVE_ROOT_KEY, id);
}
