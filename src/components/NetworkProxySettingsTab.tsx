// 职责：编辑 ClipEX 的全局网络代理并说明生效范围。
// 输入：应用设置返回的有效代理配置和持久化回调。
// 输出：系统静态代理、手动代理或显式直连设置，以及固定的安全反馈。
import { useState } from "react";
import { RestartAfterSaveError, type ProxyAction } from "./networkProxyAction";
import type { NetworkProxyConfig } from "../types/generated/NetworkProxyConfig";
import type { ProxyMode } from "../types/generated/ProxyMode";

const modes: [ProxyMode, string, string][] = [
  ["system", "跟随 Windows 系统代理", "优先使用已启用的静态代理。不支持仅用 PAC 脚本或 WPAD 自动检测；Windows 未配置任何代理时才直连。"],
  ["manual", "手动代理", "使用指定地址；建议填写代理软件的 HTTP 或混合端口。"],
  ["direct", "显式直连", "不使用 Windows 或环境变量中的代理。"],
];
const defaultProxy: NetworkProxyConfig = { mode: "system", manual_url: null };
const manualError = "请输入 HTTP、HTTPS、SOCKS5 或 SOCKS5H 代理地址，不要包含账号、密码、路径、查询参数或片段。";
// Reject credentials and other non-endpoint components before IPC. Rust validates and normalizes the host and port.
const endpointOnly = /^(?:https?|socks5h?):\/\/[^/@\\?#%\s\u0000-\u001f\u007f-\u009f]+\/?$/iu;

export function NetworkProxySettingsTab({ saved, saving, onSave }: {
  saved: NetworkProxyConfig | null;
  saving: boolean;
  onSave: (action: ProxyAction, change: NetworkProxyConfig | null) => Promise<NetworkProxyConfig | null>;
}) {
  const current = saved ?? defaultProxy;
  const [draft, setDraft] = useState(current);
  const [feedback, setFeedback] = useState("");
  const [failure, setFailure] = useState("");
  const manualUrl = draft.manual_url?.trim() ?? "";
  const dirty = current.mode !== draft.mode || (draft.mode === "manual" && (current.manual_url ?? "") !== manualUrl);

  function edit(next: NetworkProxyConfig) {
    setDraft(next);
    setFeedback("");
    setFailure("");
  }

  async function run(action: ProxyAction) {
    if (saving || (action === "save" && !dirty) || (action === "quit" && dirty)) return;
    setFeedback("");
    setFailure("");
    if (action !== "quit" && dirty && draft.mode === "manual" && !endpointOnly.test(manualUrl)) {
      setFailure(manualError);
      return;
    }
    try {
      const change = dirty ? { mode: draft.mode, manual_url: draft.mode === "manual" ? manualUrl : null } : null;
      const result = await onSave(action, change);
      if (action !== "quit") setDraft(result ?? defaultProxy);
      setFeedback(action === "restart" ? "代理设置已保存，正在重启 ClipEX…"
        : action === "quit" ? "正在退出 ClipEX…" : "代理设置已保存。");
    } catch (error) {
      if (error instanceof RestartAfterSaveError) setFailure("代理设置已保存，但未能重启 ClipEX。请彻底退出后重新打开。");
      else if (action === "quit") setFailure("未能彻底退出 ClipEX，请重试。");
      else setFailure(typeof error === "object" && error !== null && "code" in error && error.code === "invalid_proxy"
        ? manualError : "无法保存代理设置，请重试。");
    }
  }

  return (
    <form onSubmit={(event) => { event.preventDefault(); void run("save"); }}>
      <div className="max-h-[calc(100vh-12rem)] space-y-3 overflow-y-auto px-5 py-4">
        <p>设置 ClipEX 访问素材网站、AI 服务和谷歌云盘时使用的代理。Google 登录页由系统浏览器打开，沿用该浏览器的代理设置。</p>
        <fieldset disabled={saving} className="min-w-0 space-y-2 disabled:opacity-70">
          <legend className="mb-1 font-medium text-zinc-100">代理模式</legend>
          {modes.map(([mode, label, note]) => (
            <label key={mode} className="flex cursor-pointer items-start gap-2 rounded border border-white/10 px-2.5 py-2 has-[:checked]:border-sky-500/60">
              <input type="radio" name="network-proxy-mode" value={mode} checked={draft.mode === mode}
                onChange={() => edit({ ...draft, mode })} className="mt-0.5 accent-sky-500" />
              <span>
                <span className="block text-zinc-100">{label}</span>
                <span className="block text-zinc-400">{note}</span>
              </span>
            </label>
          ))}
          {draft.mode === "manual" && (
            <div className="space-y-1">
              <label htmlFor="network-proxy-address" className="block text-zinc-100">手动代理地址</label>
              <input id="network-proxy-address" type="text" required maxLength={2048} spellCheck={false} autoComplete="off"
                aria-describedby="network-proxy-address-help" value={draft.manual_url ?? ""} placeholder="例如 http://127.0.0.1:7890"
                className="h-8 w-full rounded border border-white/10 bg-[#18181b] px-2.5 text-zinc-100 outline-none focus:border-sky-500/60"
                onChange={(event) => edit({ ...draft, manual_url: event.currentTarget.value })} />
              <p id="network-proxy-address-help" className="text-zinc-400">支持 HTTP、HTTPS、SOCKS5 和 SOCKS5H；只填写代理主机和端口，不填写账号或密码。</p>
            </div>
          )}
        </fieldset>
        <p className="text-zinc-400">回环地址（localhost、127.0.0.1、::1）不经过代理。代理无法使用时不会自动改为直连。</p>
        <p className="rounded border border-amber-400/25 bg-amber-400/[0.07] p-2 text-amber-200">
          AI 请求和云盘新任务使用已保存的设置。内置浏览器在重启后应用代理变更，包括 Windows 系统代理的变更。彻底退出不会保留托盘；请先保存需要保留的更改。
        </p>
        {failure && <p role="alert" className="text-red-300">{failure}</p>}
        {feedback && <p role="status" className="text-emerald-300">{feedback}</p>}
      </div>
      <footer className="flex flex-wrap justify-end gap-2 border-t border-white/[0.08] px-5 py-3">
        <button type="button" data-network-proxy-quit disabled={dirty || saving} onClick={() => void run("quit")}
          title={dirty ? "请先保存代理设置" : "不保留托盘"}
          className="rounded px-3 py-1.5 hover:bg-white/10 disabled:opacity-40">彻底退出 ClipEX</button>
        <button type="submit" disabled={!dirty || saving}
          className="rounded px-3 py-1.5 hover:bg-white/10 disabled:opacity-40">保存代理设置</button>
        <button type="button" data-network-proxy-restart disabled={saving} onClick={() => void run("restart")}
          className="rounded bg-sky-600 px-3 py-1.5 text-white hover:bg-sky-500 disabled:opacity-40">保存并立即重启</button>
      </footer>
    </form>
  );
}
