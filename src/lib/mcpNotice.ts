// 职责：管理已读批次集合与可暂停的显示时限。
// 输入：序列化的批次 ID、单调时钟和暂停事件。
// 输出：有效已读集合和扣除已显示时间后的剩余毫秒。
export const MCP_NOTICE_MS = 9000;
export function readBatchIds(raw: string | null): Set<string> {
  try {
    const ids: unknown = JSON.parse(raw ?? "[]");
    return new Set(Array.isArray(ids) ? ids.filter((id) => typeof id === "string" && id.length > 0) : []);
  } catch { return new Set(); }
}

export function noticeClock() {
  let remaining = MCP_NOTICE_MS;
  let since: number | null = null;
  return {
    resume(now: number) {
      since ??= now;
      return Math.max(0, remaining - (now - since));
    },
    pause(now: number) {
      if (since !== null) remaining = Math.max(0, remaining - (now - since));
      since = null;
    },
  };
}
