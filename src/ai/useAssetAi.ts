// 职责：安全加载和操作当前素材的本地 AI 建议。
// 输入：素材 ID、活动库作用域与队列／库刷新代数。
// 输出：只在当前素材与当前库有效的结果和控制方法。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ScopeReader } from "../lib/workspaceTabs";
import type { AssetAi } from "../types/generated/AssetAi";
import { clearAssetAi, getAssetAi, recognizeAssetAi } from "./ipc";
import { refreshAiIndex, runAiQueueCommand, useAiRuntime } from "./runtime";
import { aiErrorText, isAiScopeCurrent } from "./uiRules.mjs";

export function useAssetAi(id: string, scopeEpoch: number, readScope: ScopeReader, reloadToken: number) {
  const { config, queue, revision, working } = useAiRuntime();
  const current = useRef<{ id: string; epoch: number } | null>(null);
  const [result, setResult] = useState<{ value: AssetAi | null; error: string } | null>(null);
  const [action, setAction] = useState<string | null>(null);
  const [actionError, setActionError] = useState("");
  const [manual, setManual] = useState<{ updatedAt: number | undefined; seenActive: boolean } | null>(null);
  const [reload, setReload] = useState(0);
  const scope = readScope();
  const rootId = scope.crossSearch ? null : scope.activeRootId;

  useLayoutEffect(() => {
    current.current = { id, epoch: scopeEpoch };
    return () => { current.current = null; };
  }, [id, scopeEpoch]);

  function canApply() {
    const selected = current.current;
    return !!selected && isAiScopeCurrent(scopeEpoch, readScope().scopeEpoch, id, selected.id) && scopeEpoch === selected.epoch;
  }

  useEffect(() => {
    if (!config?.enabled) {
      setManual(null);
      setResult(null);
      return;
    }
    let live = true;
    const activeHere = queue?.active_asset_id === id && queue.active_manual;
    void getAssetAi(id, rootId).then(
      (value) => {
        if (!live || !canApply() || (value && value.asset_id !== id)) return;
        setResult({ value, error: "" });
        if (!manual) return;
        if (value?.updated_at !== manual.updatedAt) setManual(null);
        else if (!activeHere && (manual.seenActive || queue?.phase === "idle")) {
          if (queue?.last_error_code) setActionError(aiErrorText(queue.last_error_code));
          setManual(null);
        } else if (activeHere && !manual.seenActive) {
          setManual({ ...manual, seenActive: true });
        }
      },
      (error) => {
        if (live && canApply()) setResult({ value: null, error: aiErrorText(error, "无法读取 AI 建议。") });
      },
    );
    return () => { live = false; };
  }, [config?.enabled, id, reload, reloadToken, revision, rootId, scopeEpoch, readScope]);

  async function run(next: "clear" | "recognize") {
    if (action || (next === "recognize" && manual) || !canApply()) return;
    setAction(next);
    setActionError("");
    try {
      if (next === "clear") {
        await clearAssetAi(id, rootId);
        refreshAiIndex();
        if (canApply()) {
          setManual(null);
          setResult({ value: null, error: "" });
        }
      } else {
        const started = await runAiQueueCommand(() => recognizeAssetAi(id, rootId));
        if (canApply()) setManual({
          updatedAt: result?.value?.updated_at,
          seenActive: started.active_asset_id === id && started.active_manual,
        });
      }
      if (canApply()) setReload((n) => n + 1);
    } catch (error) {
      if (canApply()) setActionError(aiErrorText(error));
    } finally {
      if (canApply()) setAction(null);
    }
  }

  return {
    config, queue, result, actionError, action, working, manual: manual !== null,
    refresh: () => setReload((n) => n + 1), run,
  };
}
