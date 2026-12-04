// 职责：协调挂载、库内路径、筛选和索引维护；委托作用域与独立查询。
// 输入：活动库与文件夹操作、扫描进度、Rust IPC 返回。
// 输出：三栏共享的活动范围、全量挂载列表和库操作回调。
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useCallback, useEffect, useRef, useState } from "react";
import { addRoot, backfillMissingColors, errorText, healthCheck, listRoots,
  pickRootFolder, removeRoot, runtimePaths, scanRoot } from "../api/ipc";
import { notify, notifyQueued } from "../lib/notice";
import { useMcpBatches } from "../mcp/useMcpBatches";
import { cancelHover, setThumbsRoot as setEngineThumbsRoot } from "../preview/engine";
import { clearPathCache } from "../preview/pathCache";
import type { FolderNode } from "../types/generated/FolderNode";
import type { HealthStatus } from "../types/generated/HealthStatus";
import type { ScanSummary } from "../types/generated/ScanSummary";
import { useFileImport } from "./useFileImport";
import { useLibraryFilters } from "./useLibraryFilters";
import { useUndoRedo } from './useUndoRedo';
import { useWorkspaceQueries } from "./useWorkspaceQueries";
import { useWorkspaceTabs } from "./useWorkspaceTabs";
import { useSubfolderPreference } from "./useSubfolderPreference";
import { INCLUDE_SUBFOLDERS_KEY } from "../lib/subfolderPreferences";

export interface ScanFeedback {
  summary: ScanSummary | null;
  error: string | null;
  forced: boolean;
  elapsedMs: number;
}

export function useLibrary() {
  const [health, setHealth] = useState<HealthStatus | null>(null);
  const [healthError, setHealthError] = useState<string | null>(null);
  const [thumbsRoot, setThumbsRoot] = useState<string | null>(null);
  const [rootsLoaded, setRootsLoaded] = useState(false);
  const [rootsReady, setRootsReady] = useState(false);
  const [folderRelPath, setFolderRelPath] = useState<string | null>(null);
  const [includeSubfolders, setIncludeSubfolders] = useSubfolderPreference(INCLUDE_SUBFOLDERS_KEY);
  const filters = useLibraryFilters();
  const { clearContentFilters } = filters;
  const onRootChanged = useCallback(() => {
    setFolderRelPath(null);
    clearContentFilters();
  }, [clearContentFilters]);
  const { activeRootId: rootId, scopeEpoch, crossSearch, roots, readScope, readRoots,
    replaceRoots, activateRoot, setCrossSearch } = useWorkspaceTabs(onRootChanged);
  const checkFolder = useCallback((nodes: FolderNode[]) => {
    setFolderRelPath((path) => path && nodes.some((node) => node.rel_dir === path) ? path : null);
  }, []);
  const { folders, tags, refreshFolders, refreshTags } = useWorkspaceQueries(scopeEpoch, readScope, checkFolder);
  const [backfillingColors, setBackfillingColors] = useState(false);
  const backfillBusy = useRef(false);
  const [scanning, setScanning] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<Record<string, ScanFeedback>>({});
  const [lastScanRootId, setLastScanRootId] = useState<string | null>(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [portalRevision, setPortalRevision] = useState(0);
  const [portalBrowseRevision, setPortalBrowseRevision] = useState(0);
  const [indexRevision, setIndexRevision] = useState(0);
  const [inboxIndexRevision, setInboxIndexRevision] = useState(0);
  const scanBusy = useRef(false);
  const [rootAction, setRootAction] = useState<string | null>(null);
  const changingRoots = rootAction !== null;
  const foregroundLock = scanning ? "正在登记素材路径" : backfillingColors ? "正在补提主色" : rootAction;
  const rootBusy = useRef(false);
  const rootRequest = useRef(0);

  const selectFolder = useCallback((folderRootId: string | null, path: string | null = null) => {
    if (folderRootId !== null && folderRootId !== readScope().activeRootId) return;
    setCrossSearch(false);
    cancelHover();
    setFolderRelPath(path);
  }, [readScope, setCrossSearch]);

  const refreshRoots = useCallback(async (activate?: string) => {
    const request = ++rootRequest.current;
    try {
      const list = await listRoots();
      if (request !== rootRequest.current) return;
      replaceRoots(list, activate);
      setRootsReady(true);
      clearPathCache();
    } catch (error) {
      if (request === rootRequest.current) throw error;
    } finally {
      if (request === rootRequest.current) setRootsLoaded(true);
    }
  }, [replaceRoots]);

  useEffect(() => {
    void healthCheck().then(setHealth).catch((e: unknown) => setHealthError(errorText(e)));
    void runtimePaths().then((p) => {
      setEngineThumbsRoot(p.thumbs_root_dir);
      setThumbsRoot(p.thumbs_root_dir);
    }).catch((e: unknown) => notify(`读取缓存目录失败：${errorText(e)}`, "error"));
    void refreshRoots().catch((e: unknown) => notify(`读取挂载目录失败：${errorText(e)}`, "error"));
    return () => { rootRequest.current++; };
  }, [refreshRoots]);

  useEffect(() => {
    let live = true;
    let unsubscribe: (() => void) | undefined;
    void getCurrentWebviewWindow().listen<null>("historical-metadata-imported", () => {
      if (live) notifyQueued("已自动导入该目录中的历史整理信息（备注、标签、评分）");
    }).then((unlisten) => {
      if (live) unsubscribe = unlisten;
      else unlisten();
    }).catch(() => { /* The optional notice does not affect scan results. */ });
    return () => { live = false; unsubscribe?.(); };
  }, []);

  const refreshLibrary = useCallback(async () => {
    clearPathCache();
    await Promise.all([refreshFolders(), refreshTags()]);
    setReloadToken((token) => token + 1);
  }, [refreshFolders, refreshTags]);
  const refreshIndexed = useCallback((refreshTree = true) => {
    clearPathCache();
    setIndexRevision((revision) => revision + 1);
    if (refreshTree) void refreshFolders();
    void refreshTags();
  }, [refreshFolders, refreshTags]);
  useEffect(() => {
    let live = true;
    let unsubscribe: (() => void) | undefined;
    let timer: number | undefined;
    const changed = new Set<string>();
    const flush = () => {
      timer = undefined;
      const mountedChanges = readRoots().filter(({ root_id }) => changed.has(root_id));
      changed.clear();
      if (!live || !mountedChanges.length) return;
      const { activeRootId, crossSearch } = readScope();
      const refreshTree = mountedChanges.some(({ root_id }) => root_id === activeRootId);
      if (refreshTree || crossSearch) refreshIndexed(refreshTree);
      else setInboxIndexRevision((revision) => revision + 1);
    };
    void getCurrentWebviewWindow().listen<string>("library-index-changed", ({ payload }) => {
      if (!live || !readRoots().some(({ root_id }) => root_id === payload)) return;
      changed.add(payload);
      timer ??= window.setTimeout(flush, 100);
    }).then((unlisten) => {
      if (live) unsubscribe = unlisten;
      else unlisten();
    }).catch(() => { /* The optional event is unavailable outside the desktop shell. */ });
    return () => { live = false; window.clearTimeout(timer); unsubscribe?.(); };
  }, [readRoots, readScope, refreshIndexed]);
  const refreshPortalArchive = useCallback(async (root: string) => {
    clearPathCache();
    const { activeRootId, crossSearch } = readScope();
    setPortalRevision((revision) => revision + 1);
    if (activeRootId === root || crossSearch) setPortalBrowseRevision((revision) => revision + 1);
    await Promise.all([activeRootId === root ? refreshFolders() : undefined,
      activeRootId === root || crossSearch ? refreshTags() : undefined]);
  }, [readScope, refreshFolders, refreshTags]);
  const history = useUndoRedo(readScope, () => { void refreshLibrary(); });
  const mcpBatches = useMcpBatches(refreshLibrary, history, readScope);

  const backfillColors = useCallback(async () => {
    if (backfillBusy.current || rootBusy.current) return;
    backfillBusy.current = true;
    setBackfillingColors(true);
    try {
      const count = await backfillMissingColors(100);
      notify(`本轮补提主色：${count} 项`);
      if (count > 0) setReloadToken((t) => t + 1);
    } catch (e) {
      const busy = typeof e === "object" && e !== null && "code" in e && e.code === "scan_busy";
      notify(busy ? "正在扫描或补提主色，请稍后再试。" : `补提主色失败：${errorText(e)}`, "error");
    } finally {
      backfillBusy.current = false;
      setBackfillingColors(false);
    }
  }, []);

  // The backend has one scan slot; the add workflow may scan while it owns the mount lock.
  const runScan = useCallback(async (target: string | null, force: boolean, reportFailure = false) => {
    if (scanBusy.current || backfillBusy.current) return;
    const ids = target ? [target] : readRoots().map((r) => r.root_id);
    if (!ids.length) return;
    scanBusy.current = true;
    if (force) notify("正在强制全量重新扫描…");
    try {
      for (const id of ids) {
        setScanning(id);
        const started = performance.now();
        let result: ScanFeedback;
        try {
          const summary = await scanRoot(id, force);
          result = { summary, error: null, forced: force, elapsedMs: performance.now() - started };
          refreshIndexed();
        } catch (e) {
          result = { summary: null, error: errorText(e), forced: force, elapsedMs: performance.now() - started };
          if (reportFailure) notify(`扫描失败：${result.error}`, "error");
        }
        setFeedback((f) => ({ ...f, [id]: result }));
        setLastScanRootId(id);
      }
    } finally {
      scanBusy.current = false;
      setScanning(null);
    }
  }, [readRoots, refreshIndexed]);

  const scan = (target: string | null, force: boolean) => {
    if (!rootBusy.current) return runScan(target, force);
  };

  const withRootLock = useCallback(async <T,>(label: string, action: () => Promise<T>): Promise<T> => {
    if (rootBusy.current || scanBusy.current || backfillBusy.current) {
      const reason = scanBusy.current ? "正在登记素材路径" : backfillBusy.current ? "正在补提主色" : "已有挂载、卸载或导入操作";
      throw new Error(`${reason}，请待当前操作结束后再试。`);
    }
    rootBusy.current = true;
    setRootAction(label);
    try { return await action(); }
    finally { rootBusy.current = false; setRootAction(null); }
  }, []);

  const changeRoots = useCallback(async (label: string, action: () => Promise<void>) => {
    try { await withRootLock(`正在${label}`, action); }
    catch (e) { notify(`${label}失败：${errorText(e)}`, "error"); }
  }, [withRootLock]);

  const mountRoot = useCallback(async (path: string) => {
    cancelHover();
    const info = await addRoot(path);
    await refreshRoots(info.root_id);
    return info;
  }, [refreshRoots]);

  const addFolder = useCallback(() => changeRoots("挂载", async () => {
    cancelHover();
    const path = await pickRootFolder();
    if (!path) return;
    const info = await mountRoot(path);
    notify(`已挂载：${info.display_path}`);
    await runScan(info.root_id, false);
  }), [changeRoots, mountRoot, runScan]);

  const mountForOnboarding = useCallback((path: string) => withRootLock("正在挂载", async () => {
    return (await mountRoot(path)).root_id;
  }), [mountRoot, withRootLock]);

  const scanAfterOnboarding = useCallback(async (rootId: string) => {
    if (rootBusy.current || scanBusy.current || backfillBusy.current) {
      throw new Error("正在处理素材，请稍后手动扫描该目录。");
    }
    await runScan(rootId, false, true);
  }, [runScan]);

  const detachRoot = useCallback((id: string) => changeRoots("卸载素材库", async () => {
    await removeRoot(id);
    replaceRoots(readRoots().filter((root) => root.root_id !== id));
    await refreshLibrary();
    notify("已卸载素材库，本地文件未删除。");
  }), [changeRoots, readRoots, replaceRoots, refreshLibrary]);

  const imports = useFileImport({ folderRelPath, readScope, readRoots, changeRoots, refreshRoots, refreshIndexed });

  function clearSearch() {
    setCrossSearch(false);
    filters.clearSearch();
  }

  function setSearchDraft(value: string) {
    if (!value.trim()) clearSearch();
    else filters.setSearchDraft(value);
  }

  function clearFilters() {
    clearContentFilters();
    selectFolder(null);
  }

  return {
    ...filters, clearSearch, setSearchDraft,
    health, healthError, thumbsRoot, roots, rootsLoaded, rootsReady, folders, rootId, scopeEpoch, readScope,
    activeRoot: roots.find((root) => root.root_id === rootId) ?? null,
    crossSearch, setCrossSearch, activateRoot, detachRoot, changingRoots, foregroundLock,
    folderRelPath, selectFolder, includeSubfolders, setIncludeSubfolders,
    tags, refreshTags, backfillColors, backfillingColors,
    hasFilters: filters.hasContentFilters || crossSearch || folderRelPath !== null,
    clearFilters, scanning, feedback, lastScanRootId, reloadToken, scan, addFolder,
    refreshFolders, refreshLibrary, refreshPortalArchive, portalRevision, portalBrowseRevision, indexRevision, inboxIndexRevision,
    ...imports, mcpBatches, history, mountForOnboarding, scanAfterOnboarding,
  };
}

export type Library = ReturnType<typeof useLibrary>;
