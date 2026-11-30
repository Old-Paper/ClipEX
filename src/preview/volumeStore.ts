// 职责：管理所有试听入口共用的音量、静音与响度标准化偏好。
// 输入：本机 WebView 持久化偏好、喇叭点击与滚轮步进。
// 输出：5% 整数步进、上次非零音量与同步变更通知，不保存素材数据。
export const PREVIEW_AUDIO_KEY = "clipex.preview-audio";
import { readPreviewAudioPrefs, reducePreviewAudio, type PreviewAudioPrefs } from "../lib/volume.ts";
export { readPreviewAudioPrefs, reducePreviewAudio, type PreviewAudioPrefs } from "../lib/volume.ts";

function load(): string | null {
  try { return globalThis.localStorage?.getItem(PREVIEW_AUDIO_KEY) ?? null; } catch { return null; }
}

let prefs = readPreviewAudioPrefs(load());
const listeners = new Set<() => void>();

export function getPreviewAudio(): PreviewAudioPrefs {
  return prefs;
}

export function subscribePreviewAudio(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function updatePreviewAudio(action: Parameters<typeof reducePreviewAudio>[1]): void {
  const next = reducePreviewAudio(prefs, action);
  if (next.percent === prefs.percent && next.muted === prefs.muted && next.normalize === prefs.normalize) return;
  prefs = next;
  try { globalThis.localStorage?.setItem(PREVIEW_AUDIO_KEY, JSON.stringify(prefs)); } catch { /* Session-only fallback. */ }
  listeners.forEach((listener) => listener());
}
