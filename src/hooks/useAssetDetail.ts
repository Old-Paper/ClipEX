// 职责：加载单选详情并丢弃切卡、刷新或卸载后的旧响应。
// 输入：单选素材 ID 与库刷新标记。
// 输出：当前 ID 对应的详情、错误或加载态。
import { useLayoutEffect, useRef, useState } from "react";
import { errorText, getAssetDetail, isAssetNotFound } from "../api/ipc";
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import type { AssetDetail } from "../types/generated/AssetDetail";
import { waitForNoteWrite } from "./noteWriteSession";

export function useAssetDetail(id: string | null, reloadToken: number, scopeEpoch: number, readScope: ScopeReader) {
  const sequence = useRef(0);
  const [result, setResult] = useState<{ id: string; detail: AssetDetail | null; error: string | null; missing: boolean } | null>(null);
  useLayoutEffect(() => {
    const request = ++sequence.current;
    const valid = () => request === sequence.current && isCurrentScope(readScope, scopeEpoch);
    // Keep the current editor mounted while a quiet index refresh revalidates this asset.
    setResult((old) => old?.id === id && old.detail && !old.missing ? old : null);
    if (!id) return;
    void waitForNoteWrite(id).then(() => valid() ? getAssetDetail(id) : null).then(
      (detail) => { if (detail && valid()) setResult({ id, detail, error: null, missing: detail.abs_path === null }); },
      (error: unknown) => {
        if (!valid()) return;
        const missing = isAssetNotFound(error);
        setResult({ id, detail: null, error: missing ? null : errorText(error), missing });
      },
    );
    return () => { sequence.current++; };
  }, [id, reloadToken, scopeEpoch, readScope]);
  return result?.id === id ? result : null;
}
