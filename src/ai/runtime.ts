// 职责：集中维护 AI 开关与队列快照，避免同一窗口重复轮询。
// 输入：配置回执、用户提交的队列命令与只读队列 IPC。
// 输出：可由工具栏、设置页与检查器共享的内存状态。
import { useSyncExternalStore } from "react";
import type { AiConfigView } from "../types/generated/AiConfigView";
import type { AiQueueView } from "../types/generated/AiQueueView";
import { getAiConfig, getAiQueue } from "./ipc";

interface Snapshot {
  config: AiConfigView | null;
  queue: AiQueueView | null;
  revision: number;
  indexRevision: number;
  working: boolean;
}

let snapshot: Snapshot = { config: null, queue: null, revision: 0, indexRevision: 0, working: false };
let timer: number | undefined;
let readingQueue = false;
let queueVersion = 0;
let configVersion = 0;
const listeners = new Set<() => void>();

function publish(patch: Partial<Snapshot>) {
  snapshot = { ...snapshot, ...patch };
  for (const listener of listeners) listener();
}

function updateQueue(queue: AiQueueView) {
  const previous = snapshot.queue;
  const changed = !previous || Object.keys(queue).some((key) => {
    const field = key as keyof AiQueueView;
    return queue[field] !== previous[field];
  });
  // Queue transitions can commit suggestions between polls, including a whole short batch.
  if (changed) publish({ queue, revision: snapshot.revision + 1, indexRevision: snapshot.indexRevision + 1 });
}

async function poll() {
  if ((!snapshot.config?.enabled && !snapshot.queue) || snapshot.working || readingQueue) return;
  readingQueue = true;
  const started = queueVersion;
  try {
    const queue = await getAiQueue();
    if (started === queueVersion) updateQueue(queue);
  } catch {
    // Transient IPC failure does not discard the last known queue state.
  } finally {
    readingQueue = false;
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (listeners.size === 1) {
    void refreshAiConfig().catch(() => {});
    timer = window.setInterval(() => void poll(), 1200);
  }
  return () => {
    listeners.delete(listener);
    if (!listeners.size) window.clearInterval(timer);
  };
}

export function useAiRuntime() {
  return useSyncExternalStore(subscribe, () => snapshot);
}

export function refreshAiIndex() {
  publish({ indexRevision: snapshot.indexRevision + 1 });
}

export function publishAiConfig(config: AiConfigView) {
  configVersion++;
  publish({ config });
  void poll();
}

export async function refreshAiConfig() {
  const started = configVersion;
  const config = await getAiConfig();
  if (started === configVersion) {
    publish({ config });
    void poll();
  }
  return snapshot.config ?? config;
}

export async function runAiQueueCommand(command: () => Promise<AiQueueView>) {
  if (snapshot.working) throw { code: "ai_busy" };
  queueVersion++;
  publish({ working: true });
  try {
    const queue = await command();
    updateQueue(queue);
    return queue;
  } finally {
    publish({ working: false });
    void poll();
  }
}
