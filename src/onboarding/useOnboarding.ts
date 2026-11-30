// 职责：协调引导的自动触发、设置重读和关闭后扫描。
// 输入：真实 Tauri 环境、已成功加载的挂载列表与设置、手动打开／完成操作。
// 输出：App 的引导开关、持久化偏好读取状态和扫描调度。
import { isTauri } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { errorText, getSettings } from "../api/ipc";
import { notify } from "../lib/notice";
import type { AppSettings } from "../types/generated/AppSettings";
import { automaticOpening, nextOpening, type Opening } from "./flow";
import { onboardingStatus } from "./ipc";

export function useOnboarding(rootCount: number | null, scan: (rootId: string) => Promise<void>) {
  const [opening, setOpening] = useState<Opening>("pending");
  const [allowed, setAllowed] = useState<boolean | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [readError, setReadError] = useState("");
  const [request, setRequest] = useState(0);
  const queuedScan = useRef<string | null>(null);
  const supported = isTauri() && !navigator.webdriver;
  const open = opening === "open";

  useEffect(() => {
    if (!supported) return;
    let live = true;
    void onboardingStatus().then((status) => {
      if (live) setAllowed(!status.onboarding_suppressed);
    }).catch(() => { if (live) setAllowed(false); });
    return () => { live = false; };
  }, [supported]);

  useEffect(() => {
    if (!isTauri() || (!supported && request === 0)) return;
    let live = true;
    void getSettings().then((value) => {
      if (live) setSettings(value);
    }).catch((error: unknown) => {
      if (live) setReadError(errorText(error));
    });
    return () => { live = false; };
  }, [supported, request]);

  useEffect(() => {
    const event = automaticOpening({ supported, allowed, rootCount, completed: settings?.onboarding_completed ?? null });
    setOpening((current) => nextOpening(current, event));
  }, [supported, allowed, rootCount, settings]);

  useEffect(() => {
    if (open || !queuedScan.current) return;
    const rootId = queuedScan.current;
    queuedScan.current = null;
    // This runs after the unmount and the normal workspace is interactive again.
    void scan(rootId).catch((error: unknown) => notify(`扫描失败：${errorText(error)}`, "error"));
  }, [open, scan]);

  function reload() {
    setSettings(null);
    setReadError("");
    setRequest((n) => n + 1);
  }

  return {
    open, settings, readError, reload,
    reopen() { reload(); setOpening((current) => nextOpening(current, "manual")); },
    dismiss(rootId: string | null = null) {
      queuedScan.current = rootId;
      setOpening((current) => nextOpening(current, "dismiss"));
    },
  };
}
