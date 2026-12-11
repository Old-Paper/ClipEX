// 职责：串行保护版权标识写入，成功后同步两个网格并核对查询成员。
// 输入：当前页面、显式选择的音视频 ID 与生成的版权状态。
// 输出：待保存状态、写入回调及供脱离分页的检查器刷新的版本。
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useLayoutEffect, useRef, useState } from "react";
import { errorText, setAssetCopyrightStatuses } from "../api/ipc";
import { notify } from "../lib/notice";
import type { CopyrightStatus } from "../types/generated/CopyrightStatus";
import type { AssetPages } from "./useAssetPages";

export function useCopyrightEdits(browse: AssetPages, inbox: AssetPages) {
  const latest = useRef([browse, inbox]);
  const busy = useRef(false);
  const [savingCopyright, setSaving] = useState(false);
  const [copyrightRevision, bumpRevision] = useState(0);
  useLayoutEffect(() => { latest.current = [browse, inbox]; }, [browse, inbox]);

  useLayoutEffect(() => {
    let live = true;
    let unsubscribe: (() => void) | undefined;
    void getCurrentWebviewWindow().listen<string>("asset-rights-updated", () => {
      if (!live) return;
      for (const pages of latest.current) pages.reconcile();
      bumpRevision((value) => value + 1);
    }).then((unlisten) => {
      if (live) unsubscribe = unlisten;
      else unlisten();
    }).catch(() => { /* The optional event is unavailable outside the desktop shell. */ });
    return () => { live = false; unsubscribe?.(); };
  }, []);

  async function onSetCopyright(ids: readonly string[], status: CopyrightStatus | null) {
    if (!ids.length || busy.current) return;
    busy.current = true;
    setSaving(true);
    try {
      await setAssetCopyrightStatuses({ asset_ids: [...ids], copyright_status: status });
      // 清除覆盖后由 SQLite 重新推导自动标识，并按当前筛选刷新两路网格。
      for (const pages of latest.current) pages.reconcile();
      bumpRevision((value) => value + 1);
    } catch (error) {
      notify(`无法保存版权标识：${errorText(error)}`, "error");
    } finally {
      busy.current = false;
      setSaving(false);
    }
  }
  return { onSetCopyright, copyrightRevision, savingCopyright };
}
