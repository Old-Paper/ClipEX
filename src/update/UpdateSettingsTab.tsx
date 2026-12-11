// 职责：展示更新设置、立即保存开关及显式检查的结果。
// 输入：共享更新上下文与用户设置操作。
// 输出：仅本页显示手动反馈；下载交给主窗口的后端命令。
import { useState } from "react";
import { useUpdate } from "./UpdateProvider";
import { updateIpc } from "./updateIpc";
import { UpdateReleaseDetails, updatePrimary, updateSecondary } from "./UpdateReleaseDetails";
import { card, groupTitle, hint, panel, row, switchInput, tabBody } from "../components/settingsUi";

const switchRow = `${row} cursor-pointer`;

export function UpdateSettingsTab() {
  const { settings, settingsFailed, checkNow, checking, setPreference, saving, clear, manual } = useUpdate();
  const [error, setError] = useState("");
  const [opening, setOpening] = useState(false);

  function save(request: () => Promise<void>) {
    setError("");
    void request().catch((failure: unknown) => {
      setError(failure instanceof Error ? failure.message : "无法保存更新设置，请重试。");
    });
  }

  async function download(url: string) {
    setOpening(true);
    setError("");
    try { await updateIpc.open(url); }
    catch { setError("无法打开下载页面，请稍后重试。"); }
    finally { setOpening(false); }
  }

  if (!settings) return settingsFailed
    ? <p role="alert" className="p-5 text-red-300">无法读取更新设置，请重新启动后重试。</p>
    : <p role="status" className="p-5 text-fg-faint">正在读取更新设置…</p>;

  const time = settings.last_update_check_ts === null
    ? "尚未检查" : new Date(settings.last_update_check_ts * 1000).toLocaleString();
  const busy = saving || checking;

  return <div className={tabBody}>
    <div className={`${panel} flex flex-wrap items-center justify-between gap-3 px-3.5 py-3`}>
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-[12px]">
        <dt className="text-fg-muted">当前版本</dt><dd className="break-all font-mono text-zinc-100">{settings.current_version}</dd>
        <dt className="text-fg-muted">上次检查</dt><dd className="tabular-nums text-zinc-100">{time}</dd>
      </dl>
      <div className="flex flex-wrap items-center gap-3">
        <button type="button" data-update-check disabled={busy || !settings.checks_available} className={updateSecondary}
          onClick={() => { setError(""); void checkNow(); }}>
          {checking ? "正在检查…" : "立即检查更新"}
        </button>
        {!settings.checks_available && <p className={hint}>当前运行模式不检查更新。</p>}
        {checking && <span role="status" className="sr-only">正在检查更新</span>}
      </div>
    </div>
    {manual?.kind === "error" && <p role="alert" className="animate-rise-in text-red-300">{manual.message}</p>}
    {manual?.kind === "up_to_date" && <p role="status" className="animate-rise-in text-zinc-300">当前已是最新版本。</p>}
    {manual?.kind === "available" && <section aria-label="可用更新" className={`${card} animate-rise-in border-sky-400/25 bg-accent-soft text-zinc-100`}>
      <p role="status" className="text-[13px] font-medium text-sky-200">发现新版本</p>
      <UpdateReleaseDetails currentVersion={settings.current_version} release={manual.release} />
      <div className="flex justify-end">
        <button type="button" data-update-manual-download className={updatePrimary} disabled={opening}
          onClick={() => void download(manual.release.url)}>前往下载</button>
      </div>
    </section>}
    <fieldset disabled={busy} className="min-w-0 text-[12px] text-zinc-100 disabled:opacity-60">
      <legend className="sr-only">更新偏好</legend>
      <div className={`${panel} divide-y divide-line`}>
        <label className={switchRow}>
          <span className="min-w-0">
            <span className="block">启动时自动检查更新</span>
            <span className={`${hint} block`}>关闭后不会自动联网检查，仍可手动检查。</span>
          </span>
          <input type="checkbox" data-update-auto checked={settings.auto_check_updates} className={switchInput}
            onChange={(event) => { const value = event.currentTarget.checked; save(() => setPreference("auto_check_updates", value)); }} />
        </label>
        <label className={switchRow}>
          <span className="min-w-0">接收早期测试版（Pre-release）更新</span>
          <input type="checkbox" data-update-prerelease checked={settings.include_prerelease_updates} className={switchInput}
            onChange={(event) => { const value = event.currentTarget.checked; save(() => setPreference("include_prerelease_updates", value)); }} />
        </label>
        <div className={row}>
          <p className="min-w-0 break-all text-fg-muted">已忽略的版本：<span className="font-mono text-zinc-100">{settings.ignored_update_version ?? "无"}</span></p>
          <button type="button" data-update-clear disabled={busy || !settings.ignored_update_version} className={updateSecondary}
            onClick={() => save(clear)}>取消忽略</button>
        </div>
      </div>
    </fieldset>
    <section aria-label="第三方许可" className="space-y-1.5">
      <h3 className={groupTitle}>第三方许可</h3>
      <div className={`${panel} space-y-1.5 px-3.5 py-3 ${hint}`}>
        <p>ClipEX 主程序采用 MIT 许可。内置 FFmpeg 8.1.4 由 FFmpeg 开发者享有版权，以独立程序运行，采用 LGPL-2.1-or-later 许可。</p>
        <p>上游源码：ffmpeg.org/releases/ffmpeg-8.1.4.tar.xz。对应源码、构建说明及第三方许可见安装目录的 sidecar/media-lgpl；可在「媒体引擎」设置中替换工具。</p>
      </div>
    </section>
    {error && <p role="alert" className="text-red-300">{error}</p>}
  </div>;
}
