// 职责：把当前正文布局与一次原生确认绑定，再允许揭开抽屉或模态。
// 输入：工作区、活动标签、当前布局键和原生 ACK。
// 输出：仅当前请求能提交成功；旧、错配或遮挡未兑现的 ACK 不放行。
import type { PortalLayoutAck } from "../types/generated/PortalLayoutAck";

export interface LayoutRequest {
  epoch: string;
  tabId: string;
  layoutSeq: number;
  key: string;
  hidden: boolean;
}

export function createLayoutBarrier() {
  let current: LayoutRequest | null = null;
  let acknowledged = false;
  return {
    invalidate() { current = null; acknowledged = false; },
    begin(request: LayoutRequest) { current = request; acknowledged = false; },
    isCurrent(request: LayoutRequest) { return current === request; },
    acknowledge(request: LayoutRequest, ack: PortalLayoutAck) {
      if (current !== request || ack.tab_id !== request.tabId || ack.layout_seq !== request.layoutSeq
          || (request.hidden && ack.visible)) return false;
      acknowledged = true;
      return true;
    },
    ready(epoch: string, tabId: string, key: string) {
      return acknowledged && current?.epoch === epoch && current.tabId === tabId && current.key === key;
    },
  };
}
