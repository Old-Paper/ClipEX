// 职责：维护主窗口的同步轮询、进度和目录顺序刷新。
// 输入：同步状态、主窗口事件及库刷新回调。
// 输出：最新状态、脱敏进度、安全错误提示与同步操作；不持有凭据。
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useCallback, useEffect, useRef, useState } from "react";
import * as ipc from "../api/ipc";
import { REMOTE_ROOT_TRASHED, syncErrorText } from "../lib/syncText";
import type { SyncProgress } from "../types/generated/SyncProgress";
import type { SyncStatus } from "../types/generated/SyncStatus";

export const syncIsActive = (status: SyncStatus | null) =>
  status?.state === "authorizing" || status?.state === "syncing";

export function useSync(refreshLibrary: () => Promise<void>) {
  const [status, setStatus] = useState<SyncStatus | null>(null);
  const [statusError, setStatusError] = useState("");
  const [progress, setProgress] = useState<SyncProgress | null>(null);
  const [tabRevision, setTabRevision] = useState(0);
  const refresh = useRef<(() => void) | null>(null);
  const flight = useRef<Promise<SyncStatus> | null>(null);
  const folderOrderRevision = useRef(0);
  const lastSuccessfulSync = useRef<SyncStatus["last_sync_at"] | undefined>(undefined);
  const trashSeen = useRef(false);
  const [trashWarning, setTrashWarning] = useState(false);
  const [trashModalOpen, setTrashModalOpen] = useState(false);

  const showTrashWarning = useCallback(() => {
    if (trashSeen.current) return;
    trashSeen.current = true;
    setTrashWarning(true);
    setTrashModalOpen(true);
  }, []);

  const clearTrashWarning = useCallback(() => {
    if (!trashSeen.current) return;
    trashSeen.current = false;
    setTrashWarning(false);
    setTrashModalOpen(false);
  }, []);

  useEffect(() => {
    let live = true;
    let timer: number | undefined;
    let busy = false;
    let refreshQueued = false;
    let progressRevision = 0;
    let unsubscribeProgress: (() => void) | undefined;
    let unsubscribeOrder: (() => void) | undefined;

    async function poll() {
      if (!live || busy) return;
      busy = true;
      let next: SyncStatus | null = null;
      // Reuse a still-pending call if React replays effect setup during development.
      const revision = progressRevision;
      const request = flight.current ??= ipc.getSyncStatus();
      try {
        next = await request;
        if (live && !refreshQueued) {
          setStatus(next);
          // Starting/retrying clears the backend error temporarily. Only a completed
          // sync re-arms the warning; polling and failed retries must not reopen it.
          if (lastSuccessfulSync.current !== undefined && next.last_sync_at !== null
            && next.last_sync_at !== lastSuccessfulSync.current) clearTrashWarning();
          lastSuccessfulSync.current = next.last_sync_at;
          if (next.last_error?.code === REMOTE_ROOT_TRASHED) showTrashWarning();
          if (revision === progressRevision) setProgress(next.progress);
          setStatusError("");
          if (next.folder_order_revision !== folderOrderRevision.current) {
            folderOrderRevision.current = next.folder_order_revision;
            void refreshLibrary();
          }
        }
      } catch (error) {
        if (live && !refreshQueued) {
          setStatus(null);
          setStatusError(syncErrorText(error));
        }
      } finally {
        if (flight.current === request) flight.current = null;
        busy = false;
        if (live) {
          const delay = refreshQueued ? 0 : syncIsActive(next) ? 1_750 : 5_000;
          refreshQueued = false;
          timer = window.setTimeout(() => void poll(), delay);
        }
      }
    }

    refresh.current = () => {
      window.clearTimeout(timer);
      if (busy) refreshQueued = true;
      else void poll();
    };
    void getCurrentWebviewWindow().listen<SyncProgress | null>("sync-progress", ({ payload }) => {
      if (!live) return;
      progressRevision += 1;
      setProgress(payload);
      if (payload === null) {
        setTabRevision((next) => next + 1);
        refresh.current?.();
      }
    }).then((unlisten) => {
      if (live) unsubscribeProgress = unlisten;
      else unlisten();
    }).catch(() => { /* Status snapshots are the fallback if subscription fails. */ });
    void getCurrentWebviewWindow().listen<null>("folder-order-changed", () => {
      if (live) refresh.current?.();
    }).then((unlisten) => {
      if (!live) return unlisten();
      unsubscribeOrder = unlisten;
      // Catch any revision committed between the first poll and listener registration.
      refresh.current?.();
    }).catch(() => { /* Status snapshots are the fallback if subscription fails. */ });
    void poll();

    return () => {
      live = false;
      unsubscribeProgress?.();
      unsubscribeOrder?.();
      refresh.current = null;
      window.clearTimeout(timer);
    };
  }, [clearTrashWarning, refreshLibrary, showTrashWarning]);

  // Refresh both on dispatch and on settlement; an IPC may return before or after work ends.
  const run = useCallback(async <T,>(dispatch: () => Promise<T>): Promise<T> => {
    const refreshNow = refresh.current;
    try {
      const pending = dispatch();
      refreshNow?.();
      return await pending;
    } finally {
      if (refresh.current === refreshNow) refreshNow?.();
      setTabRevision((next) => next + 1);
    }
  }, []);

  const runSync = useCallback((dispatch: () => Promise<void>) => run(async () => {
    try {
      await dispatch();
      clearTrashWarning();
    } catch (error) {
      if (typeof error === "object" && error !== null && "code" in error
        && error.code === REMOTE_ROOT_TRASHED) showTrashWarning();
      throw error;
    }
  }), [run, clearTrashWarning, showTrashWarning]);

  return {
    status,
    statusError,
    progress,
    tabRevision,
    getSyncConfig: ipc.getSyncConfig,
    updateSyncConfig: useCallback((config: Parameters<typeof ipc.updateSyncConfig>[0]) => (
      run(() => ipc.updateSyncConfig(config))
    ), [run]),
    startGoogleOAuth: () => run(ipc.startGoogleOAuth),
    cancelGoogleOAuth: () => run(ipc.cancelGoogleOAuth),
    disconnectGoogleAccount: () => run(ipc.disconnectGoogleAccount),
    trashWarning,
    trashModalOpen,
    dismissTrashModal: () => setTrashModalOpen(false),
    triggerSync: (action: Parameters<typeof ipc.triggerSync>[0]) => runSync(() => ipc.triggerSync(action)),
    cancelSync: () => run(ipc.cancelSync),
    getBisyncHealth: ipc.getBisyncHealth,
    prepareBisync: (...args: Parameters<typeof ipc.prepareBisync>) => runSync(() => ipc.prepareBisync(...args)),
    listSyncConflicts: ipc.listSyncConflicts,
    listSyncMediaConflicts: ipc.listSyncMediaConflicts,
    resolveSyncMediaConflict: (resolution: Parameters<typeof ipc.resolveSyncMediaConflict>[0]) => runSync(async () => {
      await ipc.resolveSyncMediaConflict(resolution);
      void refreshLibrary();
    }),
  };
}

export type SyncControls = ReturnType<typeof useSync>;
