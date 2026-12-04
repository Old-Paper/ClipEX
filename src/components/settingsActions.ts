// 职责：将主窗共享的设置与进程操作闸门绑定到本地 IPC。
// 输入：设置对话框的保存回调、网络代理动作与可选变更。
// 输出：各入口互斥的保存、彻底退出或写盘后重启请求。
import { getSettings, updateSettings } from "../api/ipc";
import { quitClipEx, restartClipEx } from "../api/lifecycle";
import { applyProxyAction, createSettingsActionGuard } from "./networkProxyAction";
import type { NetworkProxyConfig } from "../types/generated/NetworkProxyConfig";
import type { ProxyAction } from "./networkProxyAction";

export const runSettingsAction = createSettingsActionGuard();
export const runProxyAction = (action: ProxyAction, change: NetworkProxyConfig | null,
  onSaved?: (proxy: NetworkProxyConfig | null) => void) => runSettingsAction(() => applyProxyAction(action, change, {
  read: getSettings, write: updateSettings, restart: restartClipEx, quit: quitClipEx,
}, onSaved));
