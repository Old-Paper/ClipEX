// 职责：组织环境体检、账号连接、配置和手动同步操作。
// 输入：主窗口共享的同步控制器和素材挂载根。
// 输出：同步设置页与中文操作反馈；仅在标签页打开时读取表单和归档。
import { useEffect, useRef, useState } from "react";
import { syncIsActive, type SyncControls } from "../hooks/useSync";
import { useSyncTabQuery } from "../hooks/useSyncTabQuery";
import { maskedAccount, REMOTE_ROOT_MISSING, REMOTE_ROOT_TRASHED, syncErrorDetail, syncErrorText, syncPhaseText, syncStateText, syncTime } from "../lib/syncText";
import type { RootInfo } from "../types/generated/RootInfo";
import type { SyncAction } from "../types/generated/SyncAction";
import type { SyncConfigUpdate } from "../types/generated/SyncConfigUpdate";
import type { SyncConfigView } from "../types/generated/SyncConfigView";
import { BisyncHealthCard } from "./BisyncHealthCard";
import { SyncConfigForm } from "./SyncConfigForm";
import { SyncConflictsList } from "./SyncConflictsList";
import { SyncMediaConflicts } from "./SyncMediaConflicts";
import { SyncProgressBar } from "./SyncProgressBar";
import { btnOutline as actionButton, card, cardTitle, hint, tabBody, warnBox } from "./settingsUi";

const actions: [SyncAction, string][] = [["backup", "立即单向备份"], ["restore", "拉取恢复"], ["bisync", "执行双向同步"]];

export function SyncSettingsTab({ sync, roots }: { sync: SyncControls; roots: RootInfo[] }) {
  const { status, statusError, getSyncConfig, listSyncConflicts } = sync;
  const [config, setConfig] = useState<SyncConfigView | null>(null);
  const [revision, setRevision] = useState(0);
  const [loadError, setLoadError] = useState("");
  const [message, setMessage] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState("");
  const [cancelling, setCancelling] = useState(false);
  const [saving, setSaving] = useState(false);
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  const command = useRef(false);
  const cancel = useRef(false);
  const live = useRef(false);

  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);

  useEffect(() => {
    let current = true;
    void getSyncConfig().then((value) => {
      if (current) setConfig(value);
    }, (reason: unknown) => {
      if (current) setLoadError(syncErrorText(reason));
    });
    return () => { current = false; };
  }, [getSyncConfig, revision]);

  async function run(label: string, dispatch: () => Promise<void>, isCancel = false, success = "请求已受理。") {
    if (saving || (isCancel ? cancel.current : command.current || cancel.current)) return;
    const gate = isCancel ? cancel : command;
    gate.current = true;
    if (isCancel) setCancelling(true);
    else setBusy(label);
    setMessage("");
    setActionError("");
    try {
      await dispatch();
      if (live.current) setMessage(success);
    } catch (reason) {
      if (live.current) setActionError(syncErrorText(reason));
    } finally {
      gate.current = false;
      if (live.current) {
        if (isCancel) setCancelling(false);
        else setBusy("");
      }
    }
  }

  function save(update: SyncConfigUpdate) {
    return sync.updateSyncConfig(update).then((saved) => {
      if (live.current) setConfig(saved);
      return saved;
    });
  }

  const authorizing = status?.state === "authorizing";
  const syncing = sync.progress !== null || status?.state === "syncing";
  const active = syncing || syncIsActive(status);
  const locked = active || !!busy || cancelling;
  const credentialsReady = !!config?.oauth_client_id && !!config?.has_client_secret;
  const email = maskedAccount(status?.account_email ?? null);
  const needsGuardNotice = status?.state === "paused_by_guard" && !status.last_error;
  const canCheckHealth = !!status?.connected && !!config?.exchange_dir && !!config.exchange_pair_id;
  const queryEnabled = !locked && !saving;
  const health = useSyncTabQuery(sync.getBisyncHealth, sync.tabRevision, canCheckHealth && queryEnabled);
  const media = useSyncTabQuery(sync.listSyncMediaConflicts, sync.tabRevision, queryEnabled);
  const lockActions = locked || saving || !status?.connected || !status.rclone_available;

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className={tabBody}>
        <section aria-label="同步环境状态" className={card}>
          <h3 className={cardTitle}>同步环境状态</h3>
          <SyncProgressBar value={sync.progress} placement="settings" />
          <dl className="grid gap-x-6 gap-y-2.5 sm:grid-cols-2 [&_dd]:mt-0.5 [&_dd]:text-zinc-100 [&_dt]:text-[11px] [&_dt]:text-fg-faint">
            <div><dt>Google 账号</dt><dd>{status ? status.connected ? `已连接${email ? ` · ${email}` : ""}` : "未连接" : "状态未知"}</dd></div>
            <div><dt>同步状态</dt><dd>{status ? syncStateText[status.state] : "—"}{status?.current_phase && ` · ${syncPhaseText[status.current_phase]}`}</dd></div>
            <div><dt>上次同步</dt><dd className="tabular-nums">{status ? syncTime(status.last_sync_at) : "—"}</dd></div>
            <div><dt>rclone.exe</dt><dd>{status ? status.rclone_available ? "已检测到" : "未检测到" : "检测状态未知"}</dd></div>
          </dl>
          {status?.rclone_available === false && <p className={hint}>请将 rclone.exe 放入应用 sidecar/ 目录，或加入系统 PATH 后重启应用。</p>}
          {statusError && <p role="alert" className="text-amber-300">读取同步状态失败，正在重试：{statusError}</p>}
          {sync.trashWarning && <p role="alert" className={`${warnBox} font-medium`}>{syncErrorText({ code: REMOTE_ROOT_TRASHED })}</p>}
          {status?.last_error?.code === REMOTE_ROOT_MISSING && (
            <p role="alert" className={`${warnBox} whitespace-pre-line`}>
              {syncErrorDetail(status.last_error, status.last_error_phase)}
            </p>
          )}
          {((status?.last_error && status.last_error.code !== REMOTE_ROOT_TRASHED && status.last_error.code !== REMOTE_ROOT_MISSING) || needsGuardNotice) && (
            <details className={warnBox}>
              <summary className="cursor-pointer select-none marker:text-amber-300/60">{needsGuardNotice ? "查看守护暂停原因" : "查看最近一次同步错误"}</summary>
              <p className="mt-1.5 animate-fade-in">{status?.last_error ? syncErrorDetail(status.last_error, status.last_error_phase) : syncErrorText({ code: "guard_paused" })}</p>
            </details>
          )}
        </section>
        <section aria-label="Google 账号连接" className={card}>
          <h3 className={cardTitle}>Google 账号连接</h3>
          {authorizing ? (
            <>
              <p role="status" className="text-sky-300">正在等待浏览器回调，请在系统浏览器中完成授权。</p>
              <button type="button" className={actionButton} disabled={cancelling}
                onClick={() => void run("取消授权", sync.cancelGoogleOAuth, true, "已请求取消授权。")}>取消授权</button>
            </>
          ) : status?.connected ? (
            <>
              <p className="break-all text-zinc-100">已连接{email ? `：${email}` : ""}</p>
              {confirmDisconnect ? (
                <div className={`${warnBox} animate-rise-in space-y-2`}>
                  <p>仅清除本地加密账号令牌，不删除云端文件。确定断开？</p>
                  <div className="flex flex-wrap gap-2">
                    <button type="button" className={actionButton} disabled={locked || saving} onClick={() => {
                      setConfirmDisconnect(false);
                      void run("断开账号", sync.disconnectGoogleAccount, false, "已断开 Google 账号。");
                    }}>确认断开账号</button>
                    <button type="button" className={actionButton} onClick={() => setConfirmDisconnect(false)}>保留连接</button>
                  </div>
                </div>
              ) : <button type="button" className={actionButton} disabled={locked || saving} onClick={() => setConfirmDisconnect(true)}>断开账号</button>}
            </>
          ) : (
            <>
              {config && !credentialsReady && <p className={hint}>请先在下方填写并保存自托管桌面端 OAuth 的 Client ID 和 Client Secret。</p>}
              <button type="button" className={actionButton} disabled={!status || !credentialsReady || locked || saving}
                onClick={() => void run("使用 Google 账号登录", sync.startGoogleOAuth)}>使用 Google 账号登录</button>
            </>
          )}
        </section>
        {config ? <SyncConfigForm config={config} roots={roots} locked={locked} onBusy={setSaving} onSave={save} /> : loadError ? (
          <div className="flex items-center gap-2">
            <p role="alert" className="text-red-300">读取同步配置失败：{loadError}</p>
            <button type="button" className={actionButton} onClick={() => { setLoadError(""); setRevision((n) => n + 1); }}>重试</button>
          </div>
        ) : <p role="status" className="text-fg-faint">正在读取同步配置…</p>}
        <BisyncHealthCard health={health.value} loading={health.loading} error={health.error}
          locked={lockActions} enabled={canCheckHealth} refresh={health.refresh}
          prepare={(action, confirmation) => {
            const label = action === "initialize" ? "初始化双向同步" : "恢复双向同步";
            void run(label, () => sync.prepareBisync(action, confirmation), false, `已${label}。`);
          }} />
        <section aria-label="手动同步" className={card}>
          <h3 className={cardTitle}>手动同步</h3>
          <p className={hint}>手动操作跳过键鼠空闲等待；Premiere Pro 等避让软件运行或内存超阈值时，资源守护仍会拦截同步。</p>
          <div className="flex flex-wrap gap-2">
            {syncing ? (
              <button type="button" className={actionButton} disabled={cancelling}
                onClick={() => void run("取消当前同步", sync.cancelSync, true, "已请求取消同步。")}>取消当前同步</button>
            ) : actions.map(([action, label]) => (
              <button type="button" key={action} className={actionButton}
                data-testid={action === "bisync" ? "bisync-run" : undefined}
                disabled={lockActions || (action === "bisync" && health.value?.state !== "ready")}
                onClick={() => void run(label, () => sync.triggerSync(action))}>{label}</button>
            ))}
          </div>
        </section>
        <SyncMediaConflicts items={media.value} roots={roots} loading={media.loading} error={media.error}
          locked={lockActions} refresh={media.refresh} resolve={(resolution) => {
            void run("处置媒体冲突", () => sync.resolveSyncMediaConflict(resolution), false, "媒体冲突已处理，素材库已请求刷新。");
          }} />
        <SyncConflictsList load={listSyncConflicts} count={status?.conflict_count} />
      </div>
      {(busy || cancelling || message || actionError) && (
        <div className="shrink-0 animate-rise-in space-y-1 border-t border-line bg-ink-1/80 px-5 py-2.5">
          {(busy || cancelling) && <p role="status" className="text-fg-muted">{cancelling ? "正在取消…" : `正在处理：${busy}…`}</p>}
          {message && <p role="status" className="text-emerald-300">{message}</p>}
          {actionError && <p role="alert" className="break-words text-red-300">{actionError}</p>}
        </div>
      )}
    </div>
  );
}
