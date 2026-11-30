// 职责：计算试听音量和百分比反馈期限。
// 输入：音量偏好、用户操作和单调时钟。
// 输出：夹取后的音量与显示剩余时间。
const STEP = 5;
const DEFAULT_PERCENT = 50;

export interface PreviewAudioPrefs {
  readonly percent: number;
  readonly lastNonzero: number;
  readonly muted: boolean;
  readonly normalize: boolean;
}

function quantize(value: unknown, fallback: number): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return fallback;
  return Math.max(0, Math.min(100, Math.round(value / STEP) * STEP));
}

export function readPreviewAudioPrefs(json: string | null): PreviewAudioPrefs {
  let record: Partial<PreviewAudioPrefs> | null = null;
  try { record = JSON.parse(json ?? "null"); } catch { /* Ignore damaged storage. */ }
  const percent = quantize(record?.percent, DEFAULT_PERCENT);
  return {
    percent,
    lastNonzero: percent || quantize(record?.lastNonzero, DEFAULT_PERCENT) || DEFAULT_PERCENT,
    muted: percent === 0 || record?.muted === true,
    normalize: record?.normalize === true,
  };
}

export function reducePreviewAudio(
  prefs: PreviewAudioPrefs,
  action: { type: "adjust"; direction: 1 | -1 } | { type: "toggleMute" } | { type: "normalize"; enabled: boolean },
): PreviewAudioPrefs {
  if (action.type === "normalize") return { ...prefs, normalize: action.enabled };
  if (action.type === "toggleMute") {
    if (!prefs.muted) return { ...prefs, muted: true };
    const percent = prefs.lastNonzero;
    return { ...prefs, percent, lastNonzero: percent, muted: false };
  }
  if (prefs.muted && action.direction < 0) return prefs;
  const percent = quantize((prefs.muted ? 0 : prefs.percent) + action.direction * STEP, prefs.percent);
  return { ...prefs, percent, lastNonzero: percent || prefs.lastNonzero, muted: percent === 0 };
}

export function feedbackRemaining(adjustedAt: number, now: number) {
  return Math.max(0, adjustedAt + 800 - now);
}
