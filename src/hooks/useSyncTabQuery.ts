// 职责：在同步设置打开时读取子面板，拒绝旧请求或旧配置的结果。
// 输入：稳定读取函数、更新版本和允许读取的标记。
// 输出：当前数据、加载或安全错误状态，以及手动刷新函数。
import { useCallback, useEffect, useMemo, useState } from "react";
import { syncErrorText } from "../lib/syncText";

type Result<T> = { value: T; error: "" } | { value: null; error: string };

export function useSyncTabQuery<T>(load: () => Promise<T>, revision: number, enabled: boolean) {
  const [retry, setRetry] = useState(0);
  const refresh = useCallback(() => setRetry((next) => next + 1), []);
  const request = useMemo(() => ({ load, enabled }), [load, revision, enabled, retry]);
  const [response, setResponse] = useState<{ request: typeof request; result: Result<T> } | null>(null);

  useEffect(() => {
    if (!request.enabled) return;
    let live = true;
    void request.load().then((value) => {
      if (live) setResponse({ request, result: { value, error: "" } });
    }, (reason: unknown) => {
      if (live) setResponse({ request, result: { value: null, error: syncErrorText(reason) } });
    });
    return () => { live = false; };
  }, [request]);

  const current = response?.request === request ? response.result : null;
  return { value: current?.value ?? null, error: current?.error ?? "", loading: enabled && !current, refresh };
}
