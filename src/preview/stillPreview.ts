// 职责：按需协商 PSD/EXR 静帧并翻译受控 IPC 错误。
// 输入：当前素材 UUID 和预览会话的 AbortSignal。
// 输出：待 WebView 解码的 URL，或不含路径与令牌的中文错误。
import { prepareStillPreview } from "../api/ipc";

const DECODE_MESSAGE = "无法解码该损坏/不兼容文件";

function stillFailure(error: unknown): string {
  const code = typeof error === "object" && error !== null && "code" in error ? error.code : null;
  switch (code) {
    case "still_too_large": return "文件分辨率超过安全预览上限";
    case "still_decode": return DECODE_MESSAGE;
    case "still_busy": return "静帧预览正在处理其他素材，请稍后重试";
    default: return "暂时无法预览该文件，请确认原文件可读后重试";
  }
}

export type PreparedStill = { url: string } | { reason: string };

export async function loadStillPreview(assetId: string, signal: AbortSignal): Promise<PreparedStill | null> {
  let src: string;
  try {
    ({ url: src } = await prepareStillPreview(assetId));
  } catch (error) {
    return signal.aborted ? null : { reason: stillFailure(error) };
  }
  return signal.aborted ? null : { url: src };
}
