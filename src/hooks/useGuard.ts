// 职责：为已挂载的 WebView 轮询资源守护状态并响应新的降载世代。
// 输入：get_guard_status IPC、现有预览路径缓存和单例预览引擎。
// 输出：最新守护状态；每次观察到世代增长时清缓存并停播。
import { useEffect, useState } from "react";
import { getGuardStatus } from "../api/ipc";
import { stopAllPreview } from "../preview/engine";
import { clearPathCache } from "../preview/pathCache";
import type { GuardStatus } from "../types/generated/GuardStatus";

const POLL_MS = 2_000;

export function useGuard(): GuardStatus | null {
  const [status, setStatus] = useState<GuardStatus | null>(null);

  useEffect(() => {
    let live = true;
    let busy = false;
    let seenEpoch = 0;

    async function poll() {
      if (busy) return;
      busy = true;
      try {
        const next = await getGuardStatus();
        if (!live) return;
        if (next.shed_epoch > seenEpoch) {
          seenEpoch = next.shed_epoch;
          clearPathCache();
          stopAllPreview();
        }
        setStatus(next);
      } catch {
        // Do not show stale readings as current, or reset the last handled epoch.
        if (live) setStatus(null);
      } finally {
        busy = false;
      }
    }

    void poll();
    const timer = window.setInterval(() => void poll(), POLL_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, []);

  return status;
}
