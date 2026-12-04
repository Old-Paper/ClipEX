// 职责：共享媒体引擎的只读诊断快照；所有失败卡片合并为一次查询。
// 输入：主窗口具名 IPC 返回的 Rust 诊断、用户发起的重新检测或工具选择。
// 输出：供故障区域和设置页订阅的统一快照；不允许前端传入可执行路径。
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useSyncExternalStore } from "react";
import type { MediaEngineHealth } from "../types/generated/MediaEngineHealth";
import type { MediaToolKind } from "../types/generated/MediaToolKind";

const listeners = new Set<() => void>();
let health: MediaEngineHealth | null = null;
let pending: Promise<MediaEngineHealth | null> | null = null;
let revision = 0;
let readFailed = false;

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function publish(value: MediaEngineHealth) {
  health = value;
  readFailed = false;
  for (const listener of listeners) listener();
}

export function readEngineHealth() {
  if (!pending) {
    const current = revision;
    pending = invoke<MediaEngineHealth>("get_media_engine_health").then((value) => {
      if (current === revision) publish(value);
      return health;
    }).catch((error: unknown) => { readFailed = true; throw error; })
      .finally(() => { pending = null; });
  }
  return pending;
}

export function useEngineHealth() {
  const value = useSyncExternalStore(subscribe, () => health);
  useEffect(() => {
    if (!health && !readFailed) void readEngineHealth().catch(() => undefined);
  }, []);
  return value;
}

export async function changeEngine(action: "refresh" | "restore" | MediaToolKind) {
  const value = action === "refresh" ? await invoke<MediaEngineHealth>("refresh_media_engine")
    : action === "restore" ? await invoke<MediaEngineHealth>("restore_media_engine_defaults")
    : await invoke<MediaEngineHealth | null>("pick_media_engine_executable", { tool: action });
  if (value) { revision++; publish(value); }
  return value;
}
