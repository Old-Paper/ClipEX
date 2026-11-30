// 职责：定义试听响度标准化的分贝运算和音频源准入边界。
// 输入：实测综合响度、试听音量及经预览 IPC 选定的媒体 URL。
// 输出：目标增益、原生降级音量和须进一步通过浏览器 CORS 校验的源判定。
export const TARGET_LUFS = -18;
export const MAX_BOOST_DB = 6;

export function gainForLoudness(lufs: number | null): number {
  if (lufs === null || !Number.isFinite(lufs)) return 1;
  return 10 ** (Math.min(MAX_BOOST_DB, TARGET_LUFS - lufs) / 20);
}

export function nativePreviewVolume(percent: number, enabled: boolean, lufs: number | null): number {
  return percent / 100 * (enabled ? Math.min(1, gainForLoudness(lufs)) : 1);
}

export function isCorsPreviewSource(src: string): boolean {
  try {
    const url = new URL(src);
    if (url.username || url.password) return false;
    return url.protocol === "asset:" || (
      (url.protocol === "http:" || url.protocol === "https:") && url.host === "asset.localhost"
    ) || (
      url.protocol === "http:" && url.hostname === "127.0.0.1" && url.port !== "" && url.pathname === "/media"
    );
  } catch {
    return false;
  }
}
