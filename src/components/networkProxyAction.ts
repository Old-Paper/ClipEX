// 职责：串联网络代理保存与显式进程操作，区分持久化失败和重启失败。
// 输入：用户操作、可选代理变更、设置读写和生命周期 IPC 回调。
// 输出：成功保存的配置或安全错误；写盘失败时绝不发出重启请求。
import type { AppSettings } from "../types/generated/AppSettings";
import type { NetworkProxyConfig } from "../types/generated/NetworkProxyConfig";

export type ProxyAction = "save" | "restart" | "quit";
type Actions = {
  read: () => Promise<AppSettings>;
  write: (settings: AppSettings) => Promise<AppSettings>;
  restart: () => Promise<void>;
  quit: () => Promise<void>;
};

export async function applyProxyAction(action: ProxyAction, change: NetworkProxyConfig | null, actions: Actions,
  onSaved?: (saved: NetworkProxyConfig | null) => void) {
  if (action === "quit") {
    await actions.quit();
    return null;
  }
  // null is the Rust keep-current sentinel; never replay the proxy from a stale settings snapshot.
  const latest = await actions.read();
  const saved = (await actions.write({ ...latest, network_proxy: change })).network_proxy;
  onSaved?.(saved);
  if (action === "restart") await restartAfterSave(actions.restart);
  return saved;
}

export async function restartAfterSave(restart: () => Promise<void>) {
  try { await restart(); }
  catch { throw new RestartAfterSaveError(); }
}

export class RestartAfterSaveError extends Error {}

// All main-window settings writers share the same guard, even if one view unmounts during IPC.
export function createSettingsActionGuard() {
  let pending = false;
  return async <T,>(operation: () => Promise<T>): Promise<T> => {
    if (pending) throw new Error("设置操作仍在进行，请稍后重试。");
    pending = true;
    try { return await operation(); }
    finally { pending = false; }
  };
}
