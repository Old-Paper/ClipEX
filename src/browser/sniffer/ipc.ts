// 职责：封装主窗口的素材嗅探 IPC；不由网页直接访问。
// 输入：Rust 生成的页面、下载请求与库内目录类型。
// 输出：当前页面、变更事件、清空、预览及归档调用。
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { PortalDestination } from "../../types/generated/PortalDestination";
import type { SnifferDownloadRequest } from "../../types/generated/SnifferDownloadRequest";
import type { SnifferPage } from "../../types/generated/SnifferPage";

export const sniffer = {
  view: () => invoke<SnifferPage | null>("portal_sniffer_view"),
  changed: (receive: (page: SnifferPage | null) => void) =>
    listen<SnifferPage | null>("portal-sniffer-changed", ({ payload }) => receive(payload)),
  clear: (epoch: string) => invoke<void>("portal_sniffer_clear", { epoch }),
  download: (request: SnifferDownloadRequest) => invoke<string>("portal_sniffer_download", { request }),
  preview: (epoch: string, key: string) => invoke<string>("portal_sniffer_preview", { epoch, key }),
  quickTarget: (target: PortalDestination | null) => invoke<void>("portal_sniffer_quick_target", { target }),
};
