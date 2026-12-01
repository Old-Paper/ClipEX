// 职责：同步当前嗅探页面，管理当前页面的下载队列及逐行结果。
// 输入：主窗口嗅探事件、生成的页面快照和用户操作。
// 输出：可渲染的页面、清空状态和不会续跑到旧页面的下载队列。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { errorText } from "../../api/ipc";
import type { PortalDestination } from "../../types/generated/PortalDestination";
import type { SnifferPage } from "../../types/generated/SnifferPage";
import { downloadQueue } from "./downloadQueue";
import { sniffer } from "./ipc";

export type SnifferDownloadState =
  | { phase: "queued" | "downloading" | "saved" }
  | { phase: "failed"; error: string };

export function canQueueDownload(status?: SnifferDownloadState) {
  return !status || status.phase === "failed";
}

export function useSniffer(enabled: boolean, target: PortalDestination | null) {
  const [page, setPage] = useState<SnifferPage | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [clearing, setClearing] = useState(false);
  const [downloads, setDownloads] = useState<ReadonlyMap<string, SnifferDownloadState>>(() => new Map());
  const current = useRef(page);
  const clearEpoch = useRef<string | null>(null);
  const rowStates = useRef(downloads);
  const owner = useRef({}).current;
  const active = useRef(false);
  const destination = useRef<PortalDestination | null>(null);

  useLayoutEffect(() => {
    active.current = enabled;
    if (!enabled) {
      setPage(null);
      setDownloads(rowStates.current = new Map());
      setClearing(false);
      setError(null);
    }
    return () => {
      active.current = false;
      current.current = null;
      clearEpoch.current = null;
      downloadQueue.discard(owner);
    };
  }, [enabled, owner]);

  useEffect(() => {
    if (!enabled) return;
    let live = true;
    let pushes = 0;
    let revision = -1;
    let stop: (() => void) | undefined;

    function receive(next: SnifferPage | null) {
      if (next && next.revision <= revision) return;
      if (next) revision = next.revision;
      const old = current.current;
      current.current = next;
      if (old?.epoch !== next?.epoch) {
        downloadQueue.discard(owner);
        setDownloads(rowStates.current = new Map());
        clearEpoch.current = null;
        setClearing(false);
      }
      setPage(next);
      setError(null);
    }

    void (async () => {
      try {
        const unlisten = await sniffer.changed((next) => {
          if (!live || !active.current) return;
          pushes++;
          receive(next);
        });
        if (!live) { unlisten(); return; }
        stop = unlisten;
        const before = pushes;
        const next = await sniffer.view();
        if (live && active.current && before === pushes) receive(next);
      } catch (reason) {
        if (live && active.current && !pushes) setError(errorText(reason));
      }
    })();
    return () => { live = false; stop?.(); };
  }, [enabled, owner]);

  useLayoutEffect(() => {
    if (destination.current === target) return;
    destination.current = target;
    downloadQueue.discard(owner);
    const next = new Map([...rowStates.current].filter(([, state]) => state.phase !== "queued"));
    setDownloads(rowStates.current = next);
  }, [target, owner]);

  function setRow(key: string, status: SnifferDownloadState) {
    const next = new Map(rowStates.current).set(key, status);
    rowStates.current = next;
    setDownloads(next);
  }

  function cancelWaiting(epoch: string) {
    if (current.current?.epoch !== epoch) return;
    downloadQueue.discard(owner);
    const next = new Map([...rowStates.current].filter(([, state]) => state.phase !== "queued"));
    setDownloads(rowStates.current = next);
  }

  function enqueue(epoch: string, keys: string[], target: PortalDestination) {
    const snapshot = current.current;
    if (!active.current || snapshot?.epoch !== epoch || clearEpoch.current === epoch || destination.current !== target) return;
    const available = new Set(snapshot.items.map(({ key }) => key));
    for (const key of keys) {
      if (!available.has(key) || !canQueueDownload(rowStates.current.get(key))) continue;
      setRow(key, { phase: "queued" });
      downloadQueue.add(owner, async () => {
        const matches = () => active.current && current.current?.epoch === epoch;
        if (!matches() || clearEpoch.current === epoch || destination.current !== target) return;
        if (!current.current?.items.some((item) => item.key === key)) {
          setRow(key, { phase: "failed", error: "当前页面已不再提供此素材。" });
          return;
        }
        setRow(key, { phase: "downloading" });
        try {
          await sniffer.download({ epoch, key, destination: target });
          if (matches()) setRow(key, { phase: "saved" });
        } catch (reason) {
          if (matches()) setRow(key, { phase: "failed", error: errorText(reason) });
        }
      });
    }
  }

  function clear(epoch: string) {
    if (current.current?.epoch !== epoch || clearEpoch.current !== null) return;
    clearEpoch.current = epoch;
    cancelWaiting(epoch);
    setClearing(true);
    setError(null);
    void sniffer.clear(epoch).catch((reason: unknown) => {
      if (!active.current || clearEpoch.current !== epoch) return;
      clearEpoch.current = null;
      setClearing(false);
      setError(errorText(reason));
    });
  }

  return { page, error, clearing, downloads, enqueue, clear, cancelWaiting };
}

export type SnifferState = ReturnType<typeof useSniffer>;
