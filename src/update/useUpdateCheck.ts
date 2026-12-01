// 职责：协调主窗口一次性启动检查、显式检查和更新偏好写入。
// 输入：更新 IPC、启动时钟与工具栏／设置页操作。
// 输出：共享设置、过滤后的更新提醒和仅用于设置页的手动反馈。
import { isTauri } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import type { UpdateCheckResult } from "../types/generated/UpdateCheckResult";
import type { UpdateRelease } from "../types/generated/UpdateRelease";
import type { UpdateSettingsView } from "../types/generated/UpdateSettingsView";
import { updateIpc } from "./updateIpc";
import {
  canAutoCheck, CHECK_FAILED, manualOutcome, scheduleStartupCheck, selectBadge, withLatestCheckTime,
  type ManualUpdateResult,
} from "./updateState";

export function useUpdateCheck() {
  const [settings, setSettings] = useState<UpdateSettingsView | null>(null);
  const [settingsFailed, setSettingsFailed] = useState(false);
  const [candidate, setCandidate] = useState<UpdateRelease | null>(null);
  const [manual, setManual] = useState<ManualUpdateResult | null>(null);
  const [checking, setChecking] = useState(false);
  const [saving, setSaving] = useState(false);
  const current = useRef<UpdateSettingsView | null>(null);
  const live = useRef(false);
  const checkOrder = useRef(0);
  const settingsOrder = useRef(0);
  const pendingManual = useRef(false);
  const startedManual = useRef(false);
  const pendingSave = useRef(false);

  function acceptSettings(incoming: UpdateSettingsView) {
    const available = navigator.webdriver ? { ...incoming, checks_available: false } : incoming;
    current.current = withLatestCheckTime(available, current.current);
    setSettings(current.current);
  }

  async function check(manualRequest: boolean) {
    if (!current.current?.checks_available || pendingManual.current || pendingSave.current) return;
    if (manualRequest) {
      startedManual.current = true;
      pendingManual.current = true;
      setChecking(true);
      setManual(null);
    } else if (startedManual.current || !canAutoCheck(current.current)) return;
    const request = ++checkOrder.current;
    const settingsRevision = settingsOrder.current;
    const isCurrent = () => live.current && request === checkOrder.current;
    try {
      const result = await updateIpc.check(manualRequest);
      if (!isCurrent()) return;
      acceptResult(result, settingsRevision, manualRequest);
    } catch {
      if (manualRequest && isCurrent()) setManual({ kind: "error", message: CHECK_FAILED });
    } finally {
      if (manualRequest && isCurrent()) {
        pendingManual.current = false;
        setChecking(false);
      }
    }
  }

  function acceptResult(result: UpdateCheckResult, settingsRevision: number, manualRequest: boolean) {
    if (result.status === "available" || result.status === "up_to_date") {
      const latest = current.current;
      const edited = settingsRevision !== settingsOrder.current || pendingSave.current;
      acceptSettings(edited && latest ? withLatestCheckTime(latest, result.settings) : result.settings);
      const compatible = !edited || (latest?.include_prerelease_updates === result.settings.include_prerelease_updates
        && (manualRequest || latest.auto_check_updates));
      if (compatible) {
        if (result.status === "up_to_date") setCandidate(null);
        else setCandidate(result.release);
      }
    }
    if (manualRequest) setManual(manualOutcome(result));
  }

  useEffect(() => {
    if (!isTauri()) {
      setSettingsFailed(true);
      return;
    }
    live.current = true;
    let active = true;
    const load = updateIpc.settings().then((value) => {
      if (active) acceptSettings(value);
    }).catch(() => {
      if (active) setSettingsFailed(true);
    });
    const cancel = scheduleStartupCheck(() => {
      void load.then(() => { if (active) void check(false); });
    }, window.setTimeout, window.clearTimeout);
    return () => {
      cancel();
      active = false;
      live.current = false;
      checkOrder.current += 1;
    };
  }, []);

  async function write(request: () => Promise<UpdateSettingsView>, message: string) {
    if (!current.current || pendingSave.current || pendingManual.current) return;
    pendingSave.current = true;
    settingsOrder.current += 1;
    setSaving(true);
    try {
      const value = await request();
      if (!live.current) return;
      if (current.current?.include_prerelease_updates !== value.include_prerelease_updates) setManual(null);
      acceptSettings(value);
    } catch {
      throw new Error(message);
    } finally {
      pendingSave.current = false;
      if (live.current) setSaving(false);
    }
  }

  function setPreference(key: "auto_check_updates" | "include_prerelease_updates", value: boolean) {
    const latest = current.current;
    if (!latest) return Promise.resolve();
    const next = { ...latest, [key]: value };
    return write(() => updateIpc.preferences(next.auto_check_updates, next.include_prerelease_updates), "无法保存更新偏好，请重试。");
  }

  return {
    settings, settingsFailed, badge: selectBadge(settings, candidate), manual, checking, saving,
    checkNow: () => check(true), setPreference,
    ignore: (version: string) => write(() => updateIpc.ignore(version), "无法忽略此版本，请重试。"),
    clear: () => write(updateIpc.clear, "无法清除已忽略的版本，请重试。"),
  };
}
