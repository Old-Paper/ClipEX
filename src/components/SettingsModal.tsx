// 职责：管理设置对话框、应用设置持久化与各类别入口。
// 输入：get_settings/update_settings IPC、实时状态、挂载根、初始标签及关闭回调。
// 输出：有焦点约束的设置弹窗；仅提交有效设置，保留未编辑的配置字段。
import { Plus, Settings, X } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { errorText, getSettings, updateSettings } from "../api/ipc";
import type { McpBatches } from "../mcp/useMcpBatches";
import type { AppSettings } from "../types/generated/AppSettings";
import type { GuardStatus } from "../types/generated/GuardStatus";
import type { MemoryTier } from "../types/generated/MemoryTier";
import type { NetworkProxyConfig } from "../types/generated/NetworkProxyConfig";
import type { SyncControls } from "../hooks/useSync";
import type { RootInfo } from "../types/generated/RootInfo";
import { GuardStatusDetails } from "./GuardStatusView";
import { restartAfterSave, RestartAfterSaveError, type ProxyAction } from "./networkProxyAction";
import { runProxyAction, runSettingsAction } from "./settingsActions";
import { restartClipEx } from "../api/lifecycle";

const AiSettingsTab = lazy(() => import("../ai/AiSettingsTab").then((m) => ({ default: m.AiSettingsTab })));
const NetworkProxySettingsTab = lazy(() => import("./NetworkProxySettingsTab").then((m) => ({ default: m.NetworkProxySettingsTab })));
const PreviewSettingsTab = lazy(() => import("./PreviewSettingsTab").then((m) => ({ default: m.PreviewSettingsTab })));
const SyncSettingsTab = lazy(() => import("./SyncSettingsTab").then((m) => ({ default: m.SyncSettingsTab })));
const McpSettingsTab = lazy(() => import("../mcp/McpSettingsTab").then((m) => ({ default: m.McpSettingsTab })));
const UpdateSettingsTab = lazy(() => import("../update/UpdateSettingsTab").then((m) => ({ default: m.UpdateSettingsTab })));

const tabs = [
  ["performance", "性能与避让"], ["network", "网络代理"], ["sync", "谷歌云盘同步"],
  ["preview", "预览"], ["ai", "AI 识图听音"], ["mcp", "MCP 接入"], ["update", "关于 / 更新"],
] as const;
const tiers: [MemoryTier, string][] = [["one_gib", "1 GiB"], ["two_gib", "2 GiB"], ["unlimited", "不限制"]];
// Recipes mirror settingsUi.ts; this file keeps its import list fixed for the offline test harness.
const inputClass = "h-8 rounded-ctl border border-line-strong bg-ink-0 px-2.5 text-[12px] text-zinc-100 outline-none hover:border-line-hover focus:border-sky-400/60 focus:shadow-[0_0_0_3px_var(--color-accent-soft)]";
const ghost = "inline-flex h-8 items-center gap-1.5 rounded-ctl px-3 hover:bg-white/[0.06] disabled:cursor-not-allowed disabled:opacity-40";
const outline = "inline-flex h-8 items-center gap-1.5 rounded-ctl border border-line-strong bg-white/[0.03] px-3 text-zinc-200 hover:border-line-hover hover:bg-white/[0.06] hover:text-zinc-50 active:scale-[.97] disabled:cursor-not-allowed disabled:opacity-40 disabled:active:scale-100";
const primary = "inline-flex h-8 items-center rounded-ctl bg-sky-500 px-3 font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97] disabled:cursor-not-allowed disabled:opacity-40 disabled:active:scale-100";
const switchInput = "relative h-4 w-7 shrink-0 cursor-pointer appearance-none rounded-full bg-white/15 hover:bg-white/25 checked:bg-sky-500 checked:hover:bg-sky-400 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400 before:absolute before:left-0.5 before:top-0.5 before:size-3 before:rounded-full before:bg-white before:shadow-[0_1px_2px_rgb(0_0_0/.45)] before:transition-[translate] before:duration-200 before:ease-spring checked:before:translate-x-3";
const radioDot = "size-3 shrink-0 cursor-pointer appearance-none rounded-full border border-white/25 transition-[border-width,border-color] duration-200 ease-spring checked:border-[3.5px] checked:border-sky-400 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400";
const panel = "min-w-0 rounded-card border border-line bg-ink-1/60";
const groupTitle = "mb-1.5 px-0.5 text-[11px] font-medium tracking-wide text-fg-faint";
const row = "flex min-w-0 cursor-pointer items-center justify-between gap-4 px-3.5 py-2.5";

export type SettingsTab = (typeof tabs)[number][0];

function TabPanel({ id, tab, children }: { id: SettingsTab; tab: SettingsTab; children: ReactNode }) {
  // Re-shown panels restart animate-rise-in, which gives the cross-fade between tabs.
  return <section role="tabpanel" id={`settings-panel-${id}`} aria-labelledby={`settings-tab-${id}`} hidden={tab !== id}
    className="flex min-h-0 flex-1 animate-rise-in flex-col">{children}</section>;
}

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
  const indicator = useRef<HTMLSpanElement>(null);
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

  // Slide the underline under the active tab with transform only; the first placement (still invisible) skips the transition.
  useEffect(() => {
    const bar = indicator.current;
    const active = tabButtons.current[tabs.findIndex(([id]) => id === tab)];
    if (!bar || !active) return;
    const first = bar.style.opacity !== "1";
    if (first) bar.style.transitionDuration = "0s";
    bar.style.translate = `${active.offsetLeft}px 0`;
    bar.style.scale = `${active.offsetWidth / 100} 1`;
    bar.style.opacity = "1";
    if (first) { void bar.offsetWidth; bar.style.transitionDuration = ""; }
  }, [tab]);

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
      <button type="button" className={outline} onClick={() => { setReadError(""); setRetry((n) => n + 1); }}>重试</button>
    </div>
  ) : <p role="status" className="text-fg-faint">正在读取设置…</p>;

  return (
    <dialog ref={dialog} aria-labelledby="settings-title"
      onCancel={(e) => { e.preventDefault(); if (!pendingSave.current) onClose(); }}
      className="fixed inset-0 m-auto h-[min(42rem,calc(100vh-2rem))] w-[min(46rem,calc(100vw-2rem))] flex-col overflow-hidden rounded-dialog bg-ink-2 p-0 text-[12px] text-zinc-300 shadow-dialog backdrop:bg-black/60 open:flex">
      <header className="flex h-[3.25rem] shrink-0 items-center gap-1 px-5">
        <h2 id="settings-title" className="mr-auto flex items-center gap-2 text-[15px] font-semibold text-zinc-50"><Settings size={15} aria-hidden="true" className="text-fg-muted" /> 设置</h2>
        <button type="button" data-onboarding-reopen disabled={saving} onClick={onReopenOnboarding} className={`${ghost} !h-7 !px-2.5 text-zinc-300 hover:text-zinc-100`}>重新打开新手引导</button>
        <button type="button" aria-label="关闭设置" disabled={saving} onClick={onClose}
          className="grid size-7 place-items-center rounded-ctl text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94] disabled:opacity-40"><X size={16} aria-hidden="true" /></button>
      </header>
      <div role="tablist" aria-label="设置类别" className="relative flex shrink-0 gap-0.5 overflow-x-auto border-b border-line px-3.5">
        {tabs.map(([id, label], index) => (
          <button
            key={id} ref={(element) => { tabButtons.current[index] = element; }} type="button" role="tab"
            id={`settings-tab-${id}`} aria-controls={`settings-panel-${id}`} aria-selected={tab === id} tabIndex={tab === id ? 0 : -1}
            onClick={() => setTab(id)} onKeyDown={(e) => selectTab(e, index)}
            className={`my-1 h-7 shrink-0 whitespace-nowrap rounded-ctl px-2.5 ${tab === id ? "text-zinc-50" : "text-fg-muted hover:bg-white/[0.05] hover:text-zinc-200"}`}
          >{label}</button>
        ))}
        <span ref={indicator} aria-hidden="true"
          className="pointer-events-none absolute bottom-0 left-0 h-0.5 w-[100px] origin-left rounded-full bg-sky-400 opacity-0 transition-[translate,scale,opacity] duration-[240ms] ease-out-quint" />
      </div>
      <TabPanel id="performance" tab={tab}>
        <form onSubmit={onSubmit} className="flex min-h-0 flex-1 flex-col">
          <div className="min-h-12 flex-1 space-y-5 overflow-y-auto px-5 py-4">
            {!settings && loadingSettings}
            {settings && (
              <fieldset disabled={saving} className="min-w-0 space-y-5 disabled:opacity-70">
                <fieldset className="min-w-0">
                  <legend className={groupTitle}>内存档位</legend>
                  <div className={`${panel} space-y-2.5 p-3.5`}>
                    <div className="grid grid-cols-3 gap-1 rounded-ctl bg-ink-0 p-1">
                      {tiers.map(([tier, label]) => (
                        <label key={tier} className="flex h-7 cursor-pointer items-center justify-center gap-2 rounded-[5px] text-fg-muted hover:text-zinc-100 has-[:checked]:bg-ink-4 has-[:checked]:text-zinc-50 has-[:checked]:shadow-[0_1px_2px_rgb(0_0_0/.35)]">
                          <input type="radio" name="memory-tier" value={tier} checked={settings.memory_tier === tier}
                            onChange={() => setSettings({ ...settings, memory_tier: tier })} className={radioDot} />
                          {label}
                        </label>
                      ))}
                    </div>
                    <p className="text-[11px] leading-relaxed text-fg-muted">检测到 Premiere Pro、After Effects 或黑名单进程时，有效档位强制为 1 GiB，不改动此偏好。</p>
                  </div>
                </fieldset>
                <div className={`${panel} divide-y divide-line`}>
                  <label className={row}>
                    <span className="text-zinc-100">关闭窗口时保留托盘</span>
                    <input type="checkbox" checked={settings.close_to_tray} className={switchInput}
                      onChange={(e) => setSettings({ ...settings, close_to_tray: e.currentTarget.checked })} />
                  </label>
                  <label className={row}>
                    <span className="text-zinc-100">自动忽略剪辑伴生文件</span>
                    <input type="checkbox" checked={settings.ignore_sidecar_files} className={switchInput}
                      onChange={(e) => setSettings({ ...settings, ignore_sidecar_files: e.currentTarget.checked })} />
                  </label>
                  <label className={`${row} !justify-start !gap-2`}>
                    <span className="mr-auto text-zinc-100">键鼠空闲门槛</span>
                    <input type="number" required min={30} max={3600} step={1} value={idle}
                      onChange={(e) => setIdle(e.currentTarget.value)} className={`${inputClass} w-24 tabular-nums`} />
                    <span className="text-fg-faint">秒（30–3600）</span>
                  </label>
                </div>
                <div className={`${panel} space-y-2.5 p-3.5`}>
                  <label htmlFor="settings-process" className="block text-[13px] font-medium text-zinc-100">自定义进程黑名单</label>
                  <div className="flex gap-2">
                    <input id="settings-process" value={process} placeholder="例如 editor.exe" className={`${inputClass} min-w-0 flex-1`}
                      onChange={(e) => { setProcess(e.currentTarget.value); setProcessError(""); }}
                      onKeyDown={(e) => {
                        if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
                        e.preventDefault();
                        addProcess();
                      }} />
                    <button type="button" disabled={!process.trim()} onClick={addProcess} className={outline}>
                      <Plus size={13} aria-hidden="true" /> 添加
                    </button>
                  </div>
                  {processError && <p role="alert" className="text-red-300">{processError}</p>}
                  <ul className="flex flex-wrap gap-1.5 empty:hidden">
                    {settings.blacklist_processes.map((name) => (
                      <li key={name} className="flex h-6 max-w-full animate-pop-in items-center gap-1 rounded-full border border-line-strong bg-white/[0.03] pl-2.5 pr-1 text-[11px] text-zinc-200">
                        <span className="min-w-0 truncate" title={name}>{name}</span>
                        <button type="button" aria-label={`移除 ${name}`} className="grid size-4 shrink-0 place-items-center rounded-full text-fg-faint hover:bg-white/10 hover:text-zinc-100"
                          onClick={() => setSettings({ ...settings, blacklist_processes: settings.blacklist_processes.filter((item) => item !== name) })}>
                          <X size={11} aria-hidden="true" />
                        </button>
                      </li>
                    ))}
                  </ul>
                </div>
              </fieldset>
            )}
            <section aria-label="实时守护状态" className={`${panel} space-y-2.5 p-3.5`}>
              <h3 className="text-[13px] font-medium text-zinc-100">实时守护状态</h3>
              <GuardStatusDetails status={status} />
            </section>
            {saveError && <p role="alert" className="text-red-300">保存设置失败：{saveError}</p>}
          </div>
          <footer className="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-line bg-ink-1/50 px-5 py-3">
            <button type="button" data-settings-quit disabled={saving} onClick={() => void save("quit")}
              title="不保留托盘，也不保存未提交的更改" className={`${ghost} mr-auto text-fg-muted hover:text-red-200`}>彻底退出 ClipEX</button>
            <button type="button" onClick={onClose} disabled={saving} className={`${ghost} text-zinc-300 hover:text-zinc-100`}>取消</button>
            <button type="submit" disabled={!settings || !idleValid || !!process.trim() || saving} className={outline}>保存设置</button>
            <button type="button" data-settings-restart disabled={!settings || !idleValid || !!process.trim() || saving}
              onClick={() => void save("restart")} className={primary}>保存并立即重启</button>
          </footer>
        </form>
      </TabPanel>
      <TabPanel id="network" tab={tab}>
        {tab === "network" && (settings
          ? <Suspense fallback={<p role="status" className="p-5 text-fg-faint">正在加载设置…</p>}><NetworkProxySettingsTab saved={settings.network_proxy} saving={saving} onSave={saveProxy} /></Suspense>
          : <div className="px-5 py-4">{loadingSettings}</div>)}
      </TabPanel>
      <TabPanel id="sync" tab={tab}>{tab === "sync" && <Suspense fallback={<p role="status" className="p-5 text-fg-faint">正在加载设置…</p>}><SyncSettingsTab sync={sync} roots={roots} /></Suspense>}</TabPanel>
      <TabPanel id="preview" tab={tab}>{tab === "preview" && <Suspense fallback={<p role="status" className="p-5 text-fg-faint">正在加载设置…</p>}><PreviewSettingsTab /></Suspense>}</TabPanel>
      <TabPanel id="ai" tab={tab}>{tab === "ai" && <Suspense fallback={<p role="status" className="p-5 text-fg-faint">正在加载设置…</p>}><AiSettingsTab /></Suspense>}</TabPanel>
      <TabPanel id="mcp" tab={tab}>{tab === "mcp" && <Suspense fallback={<p role="status" className="p-5 text-fg-faint">正在加载 MCP 设置…</p>}><McpSettingsTab batches={mcpBatches} /></Suspense>}</TabPanel>
      <TabPanel id="update" tab={tab}>{tab === "update" && <Suspense fallback={<p role="status" className="p-5 text-fg-faint">正在加载设置…</p>}><UpdateSettingsTab /></Suspense>}</TabPanel>
    </dialog>
  );
}
