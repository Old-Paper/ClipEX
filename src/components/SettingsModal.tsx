// 职责：管理设置对话框、应用设置持久化与各类别入口。
// 输入：get_settings/update_settings IPC、实时状态、挂载根、初始标签及关闭回调。
// 输出：有焦点约束的设置弹窗；仅提交有效设置，保留未编辑的配置字段。
import { Plus, Settings, X } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { errorText, getSettings, updateSettings } from "../api/ipc";
import { AiSettingsTab } from "../ai/AiSettingsTab";
import type { McpBatches } from "../mcp/useMcpBatches";
import type { AppSettings } from "../types/generated/AppSettings";
import type { GuardStatus } from "../types/generated/GuardStatus";
import type { MemoryTier } from "../types/generated/MemoryTier";
import type { NetworkProxyConfig } from "../types/generated/NetworkProxyConfig";
import type { SyncControls } from "../hooks/useSync";
import type { RootInfo } from "../types/generated/RootInfo";
import { GuardStatusDetails } from "./GuardStatusView";
import { NetworkProxySettingsTab } from "./NetworkProxySettingsTab";
import { restartAfterSave, RestartAfterSaveError, type ProxyAction } from "./networkProxyAction";
import { runProxyAction, runSettingsAction } from "./settingsActions";
import { restartClipEx } from "../api/lifecycle";
import { PreviewSettingsTab } from "./PreviewSettingsTab";
import { SyncSettingsTab } from "./SyncSettingsTab";
import { UpdateSettingsTab } from "../update/UpdateSettingsTab";

const McpSettingsTab = lazy(() => import("../mcp/McpSettingsTab").then((module) => ({ default: module.McpSettingsTab })));

const tabs = [
  ["performance", "性能与避让"], ["network", "网络代理"], ["sync", "谷歌云盘同步"],
  ["preview", "预览"], ["ai", "AI 识图听音"], ["mcp", "MCP 接入"], ["update", "关于 / 更新"],
] as const;
const tiers: [MemoryTier, string][] = [["one_gib", "1 GiB"], ["two_gib", "2 GiB"], ["unlimited", "不限制"]];
const inputClass = "h-8 rounded border border-white/10 bg-[#18181b] px-2.5 text-zinc-100 outline-none focus:border-sky-500/60";
const secondary = "rounded px-3 py-1.5 text-zinc-300 hover:bg-white/[0.07] hover:text-zinc-100 disabled:opacity-40";
const primary = "rounded bg-sky-600 px-3 py-1.5 text-white hover:bg-sky-500 disabled:cursor-not-allowed disabled:opacity-40";

export type SettingsTab = (typeof tabs)[number][0];

export function SettingsModal({ status, sync, roots, mcpBatches, initialTab = "performance", onClose, onReopenOnboarding }: {
  status: GuardStatus | null;
  mcpBatches: McpBatches;
  sync: SyncControls;
  roots: RootInfo[];
  initialTab?: SettingsTab;
  onClose: () => void;
  onReopenOnboarding: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const tabButtons = useRef<(HTMLButtonElement | null)[]>([]);
  const pendingSave = useRef(false);
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [idle, setIdle] = useState("");
  const [process, setProcess] = useState("");
  const [processError, setProcessError] = useState("");
  const [readError, setReadError] = useState("");
  const [saveError, setSaveError] = useState("");
  const [retry, setRetry] = useState(0);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    const element = dialog.current;
    if (!element) return;
    element.showModal();
    return () => element.close();
  }, []);

  useEffect(() => {
    let live = true;
    getSettings().then((value) => {
      if (!live) return;
      setSettings(value);
      setIdle(String(value.idle_secs));
    }).catch((error: unknown) => {
      if (live) setReadError(errorText(error));
    });
    return () => { live = false; };
  }, [retry]);

  function selectTab(e: KeyboardEvent<HTMLButtonElement>, index: number) {
    let next: number;
    switch (e.key) {
      case "ArrowLeft": next = (index + tabs.length - 1) % tabs.length; break;
      case "ArrowRight": next = (index + 1) % tabs.length; break;
      case "Home": next = 0; break;
      case "End": next = tabs.length - 1; break;
      default: return;
    }
    e.preventDefault();
    setTab(tabs[next][0]);
    tabButtons.current[next]?.focus();
  }

  function addProcess() {
    if (!settings || saving) return;
    const name = process.trim();
    if (!name || /[<>:"/\\|?*\u0000-\u001f]|\.$/.test(name)) {
      setProcessError("请输入有效的进程文件名，不要填写目录或路径。");
      return;
    }
    if (settings.blacklist_processes.some((item) => item.toLowerCase() === name.toLowerCase())) {
      setProcessError("该进程已在列表中。");
      return;
    }
    setSettings({ ...settings, blacklist_processes: [...settings.blacklist_processes, name] });
    setProcess("");
    setProcessError("");
  }

  const idleValue = Number(idle);
  const idleValid = Number.isInteger(idleValue) && idleValue >= 30 && idleValue <= 3600;

  async function run<T>(operation: () => Promise<T>) {
    if (pendingSave.current) throw new Error("设置操作仍在进行，请稍后重试。");
    pendingSave.current = true;
    setSaving(true);
    try { return await operation(); }
    finally { pendingSave.current = false; setSaving(false); }
  }

  const saveProxy = (action: ProxyAction, change: NetworkProxyConfig | null) => run(() =>
    runProxyAction(action, change, (network_proxy) => setSettings((current) => current && { ...current, network_proxy })));

  async function save(action: ProxyAction) {
    if (pendingSave.current || (action !== "quit" && (!settings || !idleValid || process.trim()))) return;
    setSaveError("");
    try {
      if (action === "quit") await saveProxy("quit", null);
      else if (settings) await run(() => runSettingsAction(async () => {
        await updateSettings({ ...settings, idle_secs: idleValue, network_proxy: null });
        if (action === "restart") await restartAfterSave(restartClipEx);
        else if (dialog.current?.open) onClose();
      }));
    } catch (error) {
      if (!dialog.current?.open) return;
      setSaveError(error instanceof RestartAfterSaveError ? "设置已保存，但未能重启 ClipEX。请彻底退出后重新打开。"
        : action === "quit" ? "未能彻底退出 ClipEX，请重试。" : `保存设置失败：${errorText(error)}`);
    }
  }

  function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    void save("save");
  }

  const loadingSettings = readError ? (
    <div role="alert" className="flex items-center gap-3 text-red-300">
      <span>读取设置失败：{readError}</span>
      <button type="button" className={secondary} onClick={() => { setReadError(""); setRetry((n) => n + 1); }}>重试</button>
    </div>
  ) : <p role="status" className="text-zinc-500">正在读取设置…</p>;

  return (
    <dialog
      ref={dialog}
      aria-labelledby="settings-title"
      onCancel={(e) => { e.preventDefault(); if (!pendingSave.current) onClose(); }}
      className="fixed inset-0 m-auto h-fit max-h-[calc(100vh-2rem)] w-[min(36rem,calc(100vw-2rem))] overflow-y-auto rounded-lg border border-white/10 bg-[#202024] p-0 text-[12px] text-zinc-300 shadow-2xl backdrop:bg-black/60"
    >
      <header className="flex items-center justify-between border-b border-white/[0.08] px-5 py-3">
        <h2 id="settings-title" className="flex items-center gap-2 text-sm font-semibold text-zinc-100"><Settings size={15} aria-hidden="true" /> 设置</h2>
        <div className="flex items-center gap-2">
          <button type="button" data-onboarding-reopen disabled={saving} onClick={onReopenOnboarding} className={secondary}>重新打开新手引导</button>
          <button type="button" aria-label="关闭设置" disabled={saving} onClick={onClose} className={`${secondary} !px-1.5`}>
            <X size={16} aria-hidden="true" />
          </button>
        </div>
      </header>
      <div role="tablist" aria-label="设置类别" className="flex gap-4 overflow-x-auto border-b border-white/[0.08] px-5">
        {tabs.map(([id, label], index) => (
          <button
            key={id} ref={(element) => { tabButtons.current[index] = element; }} type="button" role="tab"
            id={`settings-tab-${id}`} aria-controls={`settings-panel-${id}`} aria-selected={tab === id} tabIndex={tab === id ? 0 : -1}
            onClick={() => setTab(id)} onKeyDown={(e) => selectTab(e, index)}
            className={`shrink-0 whitespace-nowrap border-b-2 py-2.5 ${tab === id ? "border-sky-500 text-sky-300" : "border-transparent text-zinc-400 hover:text-zinc-100"}`}
          >{label}</button>
        ))}
      </div>
      <section role="tabpanel" id="settings-panel-performance" aria-labelledby="settings-tab-performance" hidden={tab !== "performance"}>
        <form onSubmit={onSubmit}>
          <div className="max-h-[calc(100vh-12rem)] min-h-12 space-y-4 overflow-y-auto px-5 py-4">
            {!settings && loadingSettings}
            {settings && (
              <fieldset disabled={saving} className="min-w-0 space-y-4 disabled:opacity-70">
                <fieldset className="space-y-2">
                  <legend className="text-zinc-100">内存档位</legend>
                  <div className="flex flex-wrap gap-2">
                    {tiers.map(([tier, label]) => (
                      <label key={tier} className="flex items-center gap-2 rounded border border-white/10 px-2.5 py-1.5 has-[:checked]:border-sky-500/60">
                        <input type="radio" name="memory-tier" value={tier} checked={settings.memory_tier === tier}
                          onChange={() => setSettings({ ...settings, memory_tier: tier })} className="accent-sky-500" />
                        {label}
                      </label>
                    ))}
                  </div>
                  <p className="text-zinc-500">检测到 Premiere Pro、After Effects 或黑名单进程时，有效档位强制为 1 GiB，不改动此偏好。</p>
                </fieldset>
                <label className="flex items-center gap-2 text-zinc-100">
                  <input type="checkbox" checked={settings.close_to_tray} className="accent-sky-500"
                    onChange={(e) => setSettings({ ...settings, close_to_tray: e.currentTarget.checked })} /> 关闭窗口时保留托盘
                </label>
                <label className="flex items-center gap-2 text-zinc-100">
                  <input type="checkbox" checked={settings.ignore_sidecar_files} className="accent-sky-500"
                    onChange={(e) => setSettings({ ...settings, ignore_sidecar_files: e.currentTarget.checked })} /> 自动忽略剪辑伴生文件
                </label>
                <label className="flex flex-wrap items-center gap-2 text-zinc-100">
                  键鼠空闲门槛
                  <input type="number" required min={30} max={3600} step={1} value={idle}
                    onChange={(e) => setIdle(e.currentTarget.value)} className={`${inputClass} w-24`} />
                  <span className="text-zinc-500">秒（30–3600）</span>
                </label>
                <div className="space-y-2">
                  <label htmlFor="settings-process" className="block text-zinc-100">自定义进程黑名单</label>
                  <div className="flex gap-2">
                    <input id="settings-process" value={process} placeholder="例如 editor.exe" className={`${inputClass} min-w-0 flex-1`}
                      onChange={(e) => { setProcess(e.currentTarget.value); setProcessError(""); }}
                      onKeyDown={(e) => {
                        if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
                        e.preventDefault();
                        addProcess();
                      }} />
                    <button type="button" disabled={!process.trim()} onClick={addProcess} className={`${secondary} flex items-center gap-1 border border-white/10`}>
                      <Plus size={13} aria-hidden="true" /> 添加
                    </button>
                  </div>
                  {processError && <p role="alert" className="text-red-300">{processError}</p>}
                  <ul className="flex flex-wrap gap-1.5">
                    {settings.blacklist_processes.map((name) => (
                      <li key={name} className="flex max-w-full items-center gap-1 rounded border border-white/10 px-2 py-0.5">
                        <span className="min-w-0 truncate" title={name}>{name}</span>
                        <button type="button" aria-label={`移除 ${name}`} className="shrink-0 rounded p-0.5 text-zinc-500 hover:text-zinc-100"
                          onClick={() => setSettings({ ...settings, blacklist_processes: settings.blacklist_processes.filter((item) => item !== name) })}>
                          <X size={12} aria-hidden="true" />
                        </button>
                      </li>
                    ))}
                  </ul>
                </div>
              </fieldset>
            )}
            <section aria-label="实时守护状态" className="space-y-2 rounded border border-white/[0.08] bg-black/10 p-3">
              <h3 className="font-medium text-zinc-100">实时守护状态</h3>
              <GuardStatusDetails status={status} />
            </section>
            {saveError && <p role="alert" className="text-red-300">保存设置失败：{saveError}</p>}
          </div>
          <footer className="flex flex-wrap justify-end gap-2 border-t border-white/[0.08] px-5 py-3">
            <button type="button" data-settings-quit disabled={saving} onClick={() => void save("quit")}
              title="不保留托盘，也不保存未提交的更改" className={secondary}>彻底退出 ClipEX</button>
            <button type="button" onClick={onClose} disabled={saving} className={secondary}>取消</button>
            <button type="submit" disabled={!settings || !idleValid || !!process.trim() || saving} className={secondary}>保存设置</button>
            <button type="button" data-settings-restart disabled={!settings || !idleValid || !!process.trim() || saving}
              onClick={() => void save("restart")} className={primary}>保存并立即重启</button>
          </footer>
        </form>
      </section>
      <section role="tabpanel" id="settings-panel-network" aria-labelledby="settings-tab-network" hidden={tab !== "network"}>
        {settings ? <NetworkProxySettingsTab saved={settings.network_proxy} saving={saving} onSave={saveProxy} />
          : <div className="px-5 py-4">{loadingSettings}</div>}
      </section>
      <section role="tabpanel" id="settings-panel-sync" aria-labelledby="settings-tab-sync" hidden={tab !== "sync"}>
        {tab === "sync" && <SyncSettingsTab sync={sync} roots={roots} />}
      </section>
      <section role="tabpanel" id="settings-panel-preview" aria-labelledby="settings-tab-preview" hidden={tab !== "preview"}>
        {tab === "preview" && <PreviewSettingsTab />}
      </section>
      <section role="tabpanel" id="settings-panel-ai" aria-labelledby="settings-tab-ai" hidden={tab !== "ai"}>
        {tab === "ai" && <AiSettingsTab />}
      </section>
      <section role="tabpanel" id="settings-panel-mcp" aria-labelledby="settings-tab-mcp" hidden={tab !== "mcp"}>
        {tab === "mcp" && <Suspense fallback={<p role="status" className="p-5">正在加载 MCP 设置…</p>}>
          <McpSettingsTab batches={mcpBatches} />
        </Suspense>}
      </section>
      <section role="tabpanel" id="settings-panel-update" aria-labelledby="settings-tab-update" hidden={tab !== "update"}>
        {tab === "update" && <UpdateSettingsTab />}
      </section>
    </dialog>
  );
}
