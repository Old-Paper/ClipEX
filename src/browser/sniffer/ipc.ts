// 职责：封装主窗口 IPC，并按标签和桶修订接收嗅探快照。
// 输入：Rust 生成的请求、快照及事件类型。
// 输出：类型化调用；新桶、空桶由 Rust 快照确认，不信迟到事件。
import { invoke } from "@tauri-apps/api/core";
import { documentTabEvent } from "./documentEvent.ts";
import type { PortalDestination } from "../../types/generated/PortalDestination";
import type { PortalDirectRequest } from "../../types/generated/PortalDirectRequest";
import type { PortalJobStatus } from "../../types/generated/PortalJobStatus";
import type { PortalTargetAck } from "../../types/generated/PortalTargetAck";
import type { SnifferChange } from "../../types/generated/SnifferChange";
import type { SnifferDownloadRequest } from "../../types/generated/SnifferDownloadRequest";
import type { SnifferPage } from "../../types/generated/SnifferPage";

export const sniffer = {
  view: (tabId: string) => invoke<SnifferPage | null>("portal_sniffer_view", { tabId }),
  changed: documentTabEvent<SnifferChange>("portal-sniffer-changed"),
  clear: (tabId: string, epoch: string) => invoke<void>("portal_sniffer_clear", { tabId, epoch }),
  download: (request: SnifferDownloadRequest) => invoke<string>("portal_sniffer_download", { request }),
  direct: (request: PortalDirectRequest) => invoke<string>("portal_direct_download", { request }),
  jobStatus: documentTabEvent<PortalJobStatus>("portal-direct-status"),
  preview: (tabId: string, epoch: string, key: string) =>
    invoke<string>("portal_sniffer_preview", { tabId, epoch, key }),
  quickTarget: (workspaceEpoch: string, tabId: string, target: PortalDestination | null, selectionSeq: number) =>
    invoke<PortalTargetAck>("portal_sniffer_quick_target", { workspaceEpoch, tabId, target, selectionSeq }),
};

export function snifferError(reason: unknown, fallback: string) {
  return typeof reason === "object" && reason !== null && "message" in reason &&
    typeof reason.message === "string" && /\p{Script=Han}/u.test(reason.message) ? reason.message : fallback;
}

export function watchSnifferPage(tabId: string, receive: (page: SnifferPage | null) => void, fail: (reason: unknown) => void) {
  let live = true;
  let current: SnifferPage | null = null;
  let pending = false;
  let dirty = false;
  const apply = (page: SnifferPage | null) => { current = page; receive(page); };

  async function refresh() {
    if (!live) return;
    dirty = true;
    if (pending) return;
    pending = true;
    while (live && dirty) {
      dirty = false;
      try {
        const next = await sniffer.view(tabId);
        const newer = next && (next.epoch !== current?.epoch || next.revision > current.revision);
        if (live && !dirty && (!next || (next.tab_id === tabId && newer))) apply(next);
      } catch (reason) { if (live && !dirty) fail(reason); }
    }
    pending = false;
  }

  const subscription = sniffer.changed(tabId, ({ epoch, revision, page }) => {
    if (!live) return;
    if (page && (page.tab_id !== tabId || page.epoch !== epoch || page.revision !== revision)) return;
    if (current && epoch === current.epoch && revision <= current.revision) return;
    if (page && epoch === current?.epoch && !pending) apply(page);
    else void refresh();
  });
  void subscription.ready.then(refresh).catch((reason: unknown) => { if (live) fail(reason); });

  return { refresh, stop: () => { live = false; subscription.stop(); } };
}
