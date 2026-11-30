// 职责：后台解码原图后再替换显示，并提供“系统默认打开”的统一入口。
// 输入：已由 Rust 验证并经 convertFileSrc 生成的原图 URL；素材 UUID。
// 输出：解码完成的 URL（未完成为 null）；打开失败经通知总线提示。卸载即中止解码。
import { useEffect, useState } from "react";
import { openAssetExternal } from "../api/ipc";
import { notify } from "../lib/notice";
import { cancelHover } from "./engine";

export function useDecodedImage(src: string | null): string | null {
  const [ready, setReady] = useState<string | null>(null);
  useEffect(() => {
    if (!src) return;
    let alive = true;
    const img = new Image();
    img.decoding = "async";
    img.src = src;
    img.decode().then(
      () => {
        if (alive) setReady(src);
      },
      () => undefined, // keep the 320px cover when the original cannot be decoded
    );
    return () => {
      alive = false;
      img.removeAttribute("src");
    };
  }, [src]);
  return src !== null && ready === src ? ready : null;
}

export function openExternal(assetId: string): void {
  cancelHover();
  openAssetExternal(assetId).catch(() => notify("无法用系统默认应用打开原文件", "error"));
}
