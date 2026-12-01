// 职责：监听主窗口已提交的媒体索引事件。
// 输入：Tauri 批量事件与当前分页回调。
// 输出：稳定订阅，卸载后忽略事件并解除监听。
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useEffect, useLayoutEffect, useRef } from "react";
import type { MediaMetadataUpdate } from "../types/generated/MediaMetadataUpdate";

export function useMediaMetadataUpdates(enabled: boolean, receive: (updates: MediaMetadataUpdate[]) => void) {
  const callback = useRef(receive);
  useLayoutEffect(() => { callback.current = receive; }, [receive]);
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    let stop: (() => void) | undefined;
    void getCurrentWebviewWindow().listen<MediaMetadataUpdate[]>("media-metadata-updated", ({ payload }) => {
      if (live) callback.current(payload);
    }).then((unlisten) => {
      if (live) stop = unlisten;
      else unlisten();
    }).catch(() => { /* Queries still work without live events. */ });
    return () => { live = false; stop?.(); };
  }, [enabled]);
}
