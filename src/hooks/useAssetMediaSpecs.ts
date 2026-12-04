// 职责：共享同一素材的在途规格请求；切换选择时忽略旧结果。
// 输入：已选素材 UUID 与可选的素材库刷新标记。
// 输出：当前素材的规格、加载态或安全的原因码；不缓存完成的探测。
import { useLayoutEffect, useState } from "react";
import { getAssetMediaSpecs } from "../api/ipc";
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import type { AssetMediaSpecs } from "../types/generated/AssetMediaSpecs";

const pending = new Map<string, Promise<AssetMediaSpecs>>();
const RETRY_MS = [250, 500, 1000, 2000, 3000] as const;

export function requestAssetMediaSpecs(assetId: string, scopeEpoch?: number, reloadToken?: number): Promise<AssetMediaSpecs> {
  const key = `${scopeEpoch ?? "preview"}:${reloadToken ?? "current"}:${assetId}`;
  const existing = pending.get(key);
  if (existing) return existing;
  const request = getAssetMediaSpecs(assetId).finally(() => {
    if (pending.get(key) === request) pending.delete(key);
  });
  pending.set(key, request);
  return request;
}

type SpecsState =
  | { state: "idle" | "loading"; specs: null; code: null }
  | { state: "ready"; specs: AssetMediaSpecs; code: null }
  | { state: "unavailable"; specs: null; code: string | null };

export function useAssetMediaSpecs(id: string | null, reloadToken: number, scopeEpoch: number, readScope: ScopeReader): SpecsState {
  const [result, setResult] = useState<{ id: string; reloadToken: number; value: SpecsState } | null>(null);
  useLayoutEffect(() => {
    setResult(null);
    if (id === null) return;
    let active = true;
    const valid = () => active && isCurrentScope(readScope, scopeEpoch);
    // Let a rapid keyboard traversal settle before opening any originals.
    let timer = window.setTimeout(() => probe(id, 0), 120);
    function probe(assetId: string, attempt: number) {
      if (!valid()) return;
      void requestAssetMediaSpecs(assetId, scopeEpoch, reloadToken).then(
        (specs) => {
          if (valid()) setResult({ id: assetId, reloadToken, value: { state: "ready", specs, code: null } });
        },
        (error: unknown) => {
          const code = typeof error === "object" && error !== null && "code" in error
            && typeof error.code === "string" ? error.code : null;
          if (!valid()) return;
          const delay = RETRY_MS[attempt];
          if (code === "media_specs_busy" && delay !== undefined) {
            timer = window.setTimeout(() => probe(assetId, attempt + 1), delay);
            return;
          }
          setResult({ id: assetId, reloadToken, value: { state: "unavailable", specs: null, code } });
        },
      );
    }
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [id, reloadToken, scopeEpoch, readScope]);
  if (id === null) return { state: "idle", specs: null, code: null };
  return result?.id === id && result.reloadToken === reloadToken
    ? result.value : { state: "loading", specs: null, code: null };
}
