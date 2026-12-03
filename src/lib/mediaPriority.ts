// 职责：合并两个窗格的可见待补素材与最新悬停目标，限制优先级更新频率。
// 输入：网格视口内的 ID、悬停 ID、可替换的发送与定时动作。
// 输出：至多 64 个可见 ID 与一个悬停 ID 的完整优先级快照。
import type { AssetCardView } from "../types/generated/AssetCardView";

export function needsMediaEnrichment(card: Pick<AssetCardView, "thumb_status"> | undefined) {
  return !!card && (card.thumb_status === null || card.thumb_status === "pending");
}

export function visiblePendingIds(items: readonly AssetCardView[], rows: readonly { index: number; start: number; end: number }[],
  top: number, height: number) {
  if (height <= 0) return [];
  return rows.flatMap(({ index, start, end }) => start < top + height && end > top && needsMediaEnrichment(items[index])
    ? [items[index].asset_id] : []);
}

export function createMediaPriority(send: (visibleIds: string[], hoveredId: string | null) => void,
  defer: (dispatch: () => void) => void = (dispatch) => { setTimeout(dispatch, 80); }) {
  const visible = new Map<string, readonly string[]>();
  let hover: { lane: string; id: string } | null = null;
  let sent = JSON.stringify([[], null]);
  let scheduled = false;

  function dispatch() {
    const ids = [...new Set([...visible.values()].flat())].slice(0, 64);
    const id = hover?.id ?? null;
    const key = JSON.stringify([ids, id]);
    if (key === sent) return;
    sent = key;
    send(ids, id);
  }

  function later() {
    if (scheduled) return;
    scheduled = true;
    defer(() => { scheduled = false; dispatch(); });
  }

  return {
    viewport(lane: string, ids: readonly string[]) {
      if (ids.length) visible.set(lane, ids);
      else {
        visible.delete(lane);
        if (hover?.lane === lane) hover = null;
      }
      later();
    },
    enter(lane: string, id: string) {
      hover = { lane, id };
      dispatch();
    },
    leave(lane: string, id: string) {
      if (hover?.lane !== lane || hover.id !== id) return;
      hover = null;
      later();
    },
  };
}
