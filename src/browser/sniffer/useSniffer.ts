// 职责：按标签同步嗅探桶，管理当前文档的下载队列及逐行结果。
// 输入：当前标签、已经确认的目标修订、嗅探快照和用户操作。
// 输出：当前标签的页面、清空状态和不会续跑到旧页面或目录的下载队列。
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { PortalDestination } from "../../types/generated/PortalDestination";
import type { PortalJobStatus } from "../../types/generated/PortalJobStatus";
import type { SnifferPage } from "../../types/generated/SnifferPage";
import { downloadQueue } from "./downloadQueue";
import { sniffer, snifferError, watchSnifferPage } from "./ipc";

export type SnifferDownloadState =
  | { phase: "queued" | "downloading" | "saved" | "duplicate" }
  | { phase: "failed"; error: string };

export function canQueueDownload(status?: SnifferDownloadState) {
  return !status || status.phase === "failed";
}

const noDownloads: ReadonlyMap<string, SnifferDownloadState> = new Map();
const initial = { page: null, error: null, clearing: false, downloads: noDownloads };
type RenderState = {
  page: SnifferPage | null;
  error: string | null;
  clearing: boolean;
  downloads: ReadonlyMap<string, SnifferDownloadState>;
};

export function useSniffer(tabId: string | null, target: PortalDestination | null, targetRev: number | null) {
  const scope = useMemo(() => ({ tabId }), [tabId]);
  const [rendered, setRendered] = useState<{ scope: typeof scope; value: RenderState }>();
  const current = useRef<{
    scope: typeof scope;
    value: RenderState;
    refresh: () => Promise<void>;
    listenReady: Promise<boolean>;
    receipts: Map<string, (status: PortalJobStatus) => void>;
  }>();
  const auth = useRef<{ target: PortalDestination; rev: number }>();

  function update(changes: Partial<RenderState>) {
    const active = current.current;
    if (active?.scope !== scope) return;
    active.value = { ...active.value, ...changes };
    setRendered({ scope, value: active.value });
  }

  useLayoutEffect(() => {
    if (!tabId) return;
    let live = true;
    const receipts = new Map<string, (status: PortalJobStatus) => void>();
    const jobs = sniffer.jobStatus(tabId, (status) => {
      if (live) receipts.get(status.request_id)?.(status);
    });
    const listenReady = jobs.ready.then(() => live, () => false);
    const owner = { scope, value: initial as RenderState, refresh: async () => {}, listenReady, receipts };
    current.current = owner;
    const watch = watchSnifferPage(tabId, (page) => {
      if (current.current !== owner) return;
      const old = owner.value.page;
      if (page?.epoch !== old?.epoch) {
        downloadQueue.discard(scope);
        update({ page, error: null, clearing: false, downloads: noDownloads });
      } else {
        const keys = new Set(page?.items.map(({ key }) => key));
        const downloads = new Map([...owner.value.downloads].filter(([key]) => keys.has(key)));
        update({ page, error: null, downloads });
      }
    }, (reason) => update({ error: snifferError(reason, "无法读取嗅探结果，请刷新页面后重试。") }));
    owner.refresh = watch.refresh;
    return () => {
      live = false;
      watch.stop();
      jobs.stop();
      receipts.clear();
      current.current = undefined;
      downloadQueue.discard(scope);
    };
  }, [scope, tabId]);

  const rootId = target?.root_id;
  const relDir = target?.rel_dir;
  useLayoutEffect(() => {
    if (tabId && rootId && relDir !== undefined && targetRev !== null) {
      auth.current = { rev: targetRev, target: { root_id: rootId, rel_dir: relDir } };
    }
    return () => {
      auth.current = undefined;
      cancelWaiting();
    };
  }, [scope, tabId, rootId, relDir, targetRev]);

  function cancelWaiting(epoch?: string) {
    const active = current.current;
    if (active?.scope !== scope || (epoch && active.value.page?.epoch !== epoch)) return;
    downloadQueue.discard(scope);
    update({ downloads: new Map([...active.value.downloads].filter(([, state]) => state.phase !== "queued")) });
  }

  function setRow(key: string, status: SnifferDownloadState) {
    const active = current.current;
    if (active?.scope === scope) update({ downloads: new Map(active.value.downloads).set(key, status) });
  }

  function enqueue(epoch: string, keys: string[], destination: PortalDestination, primary = false) {
    const owner = current.current;
    const grant = auth.current;
    if (!tabId || owner?.scope !== scope || owner.value.page?.epoch !== epoch || owner.value.clearing ||
        !grant || grant.rev !== targetRev || grant.target.root_id !== destination.root_id ||
        grant.target.rel_dir !== destination.rel_dir) return;
    const available = new Set(owner.value.page.items.map(({ key }) => key));
    for (const key of keys) {
      if (!available.has(key) || (primary && owner.value.page.primary_key !== key) ||
          !canQueueDownload(owner.value.downloads.get(key))) continue;
      setRow(key, { phase: "queued" });
      downloadQueue.add(scope, async () => {
        const matches = () => current.current === owner && owner.value.page?.epoch === epoch &&
          owner.value.page.items.some((item) => item.key === key);
        const listening = await owner.listenReady;
        if (!matches() || owner.value.clearing || auth.current !== grant) return;
        if (primary && owner.value.page?.primary_key !== key) {
          setRow(key, { phase: "failed", error: "主素材已变化，请重新点击保存。" });
          return;
        }
        if (!listening) {
          setRow(key, { phase: "failed", error: "无法接收下载状态，请重新打开此标签。" });
          return;
        }
        const request = { tab_id: tabId, epoch, key, target_rev: grant.rev, request_id: crypto.randomUUID() };
        let terminal = false;
        owner.receipts.set(request.request_id, (status) => {
          if (terminal || status.epoch !== epoch || !matches()) return;
          if (status.state === "downloading") setRow(key, { phase: "downloading" });
          if (status.state === "saved" || status.state === "duplicate" || status.state === "failed") {
            terminal = true;
            if (status.state !== "failed") setRow(key, { phase: status.state });
            else setRow(key, { phase: "failed", error: snifferError(status, "保存失败，请重试。") });
          }
        });
        try {
          if (primary) await sniffer.direct(request);
          else await sniffer.download({ ...request, destination: grant.target });
          if (!terminal && matches()) setRow(key, { phase: "saved" });
        } catch (reason) {
          if (!terminal && matches()) setRow(key, { phase: "failed", error: snifferError(reason, "保存失败，请重试。") });
        } finally {
          owner.receipts.delete(request.request_id);
        }
      });
    }
  }

  function clear(epoch: string) {
    const owner = current.current;
    if (!tabId || owner?.scope !== scope || owner.value.page?.epoch !== epoch || owner.value.clearing) return;
    cancelWaiting(epoch);
    update({ clearing: true, error: null });
    void sniffer.clear(tabId, epoch).then(() => owner.refresh()).catch((reason: unknown) => {
      if (current.current !== owner || owner.value.page?.epoch !== epoch) return;
      update({ clearing: false, error: snifferError(reason, "无法清空嗅探结果，请重试。") });
    });
  }

  const visible = rendered?.scope === scope ? rendered.value : initial;
  return { ...visible, enqueue, clear, cancelWaiting };
}

export type SnifferState = ReturnType<typeof useSniffer>;
