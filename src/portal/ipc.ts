// 职责：封装仅主窗口可用的素材网 IPC。
// 输入：Rust 导出的素材网契约及用户操作。
// 输出：类型化命令结果和可取消的主窗口通知监听。
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { PortalArchiveRequest } from "../types/generated/PortalArchiveRequest";
import type { PortalChange } from "../types/generated/PortalChange";
import type { PortalContentKind } from "../types/generated/PortalContentKind";
import type { PortalDirectoryMemory } from "../types/generated/PortalDirectoryMemory";
import type { PortalInboxCount } from "../types/generated/PortalInboxCount";
import type { PortalLayoutAck } from "../types/generated/PortalLayoutAck";
import type { PortalTabView } from "../types/generated/PortalTabView";
import type { PortalMode } from "../types/generated/PortalMode";
import type { PortalNavigation } from "../types/generated/PortalNavigation";
import type { PortalSite } from "../types/generated/PortalSite";
import type { PortalTargets } from "../types/generated/PortalTargets";
import type { PortalViewport } from "../types/generated/PortalViewport";
import type { PortalWorkspaceView } from "../types/generated/PortalWorkspaceView";

export const portal = {
  sites: () => invoke<PortalSite[]>("portal_sites"),
  state: () => invoke<PortalWorkspaceView>("portal_state"),
  changed: (receive: (change: PortalChange) => void) =>
    listen<PortalChange>("portal-changed", (event) => receive(event.payload)),
  validate: (site: PortalSite) => invoke<PortalSite>("portal_validate_site", { site }),
  newTab: (workspaceEpoch: string) => invoke<PortalTabView>("portal_tab_new", { workspaceEpoch }),
  activate: (workspaceEpoch: string, tabId: string, viewport: PortalViewport, retry: boolean) =>
    invoke<void>("portal_activate", { workspaceEpoch, tabId, viewport, retry }),
  go: (workspaceEpoch: string, tabId: string, url: string, siteId: string | null, viewport: PortalViewport) =>
    invoke<void>("portal_tab_go", { workspaceEpoch, tabId, url, siteId, viewport }),
  resize: (workspaceEpoch: string, tabId: string, layoutSeq: number, viewport: PortalViewport, occluded: boolean) =>
    invoke<PortalLayoutAck>("portal_resize", { workspaceEpoch, tabId, layoutSeq, viewport, occluded }),
  navigate: (workspaceEpoch: string, tabId: string, action: PortalNavigation) =>
    invoke<void>("portal_navigate", { workspaceEpoch, tabId, action }),
  sleep: (workspaceEpoch: string) => invoke<void>("portal_sleep", { workspaceEpoch }),
  forget: (workspaceEpoch: string, tabId: string) => invoke<void>("portal_forget", { workspaceEpoch, tabId }),
  suspendBackground: (workspaceEpoch: string) => invoke<number>("portal_tab_suspend_background", { workspaceEpoch }),
  settings: (mode: PortalMode, targets: PortalTargets, includeWebTags: boolean, includeCertificate: boolean) =>
    invoke<void>("portal_settings", { mode, targets, includeWebTags, includeCertificate }),
  archive: (request: PortalArchiveRequest, remember: boolean, includeCertificate: boolean) =>
    invoke<void>("portal_archive", { request, remember, includeCertificate, useDefault: !remember }),
  directoryMemory: (rootId: string) => invoke<PortalDirectoryMemory[]>("portal_directory_memory", { rootId }),
  setDefaultDirectory: (rootId: string, relDir: string) => invoke<void>("portal_set_default_directory", { rootId, relDir }),
  clearDirectoryMemory: (rootId: string, kind: PortalContentKind) => invoke<void>("portal_clear_directory_memory", { rootId, kind }),
  inboxCounts: () => invoke<PortalInboxCount[]>("portal_inbox_counts"),
  archiveAll: () => invoke<void>("portal_archive_all"),
  discard: (id: string) => invoke<void>("portal_discard", { id }),
  youtube: () => invoke<void>("portal_open_youtube"),
};
