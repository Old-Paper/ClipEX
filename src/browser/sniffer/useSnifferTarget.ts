// 职责：将当前活动标签的保存目录提交给 Rust，并校验目录授权 ACK。
// 输入：工作区/标签身份、选中目录和网页就绪状态。
// 输出：仅当前选择确认后的目录和授权修订；失效时不复用。
import { useLayoutEffect, useMemo, useState } from "react";
import type { PortalDestination } from "../../types/generated/PortalDestination";
import { sniffer, snifferError } from "./ipc";

let nextSelectionSeq = 0;

export function useSnifferTarget(
  workspaceEpoch: string | null, tabId: string | null, target: PortalDestination | null, ready: boolean,
) {
  const rootId = target?.root_id;
  const relDir = target?.rel_dir;
  const choice = useMemo(() => ({
    workspaceEpoch, tabId,
    target: ready && rootId && relDir !== undefined ? { root_id: rootId, rel_dir: relDir } : null,
  }), [workspaceEpoch, tabId, rootId, relDir, ready]);
  const [result, setResult] = useState<{ choice: typeof choice; rev: number | null; error: string | null }>();

  useLayoutEffect(() => {
    if (!choice.workspaceEpoch || !choice.tabId) return;
    const { workspaceEpoch, tabId, target } = choice;
    let live = true;
    const selectionSeq = ++nextSelectionSeq;
    void sniffer.quickTarget(workspaceEpoch, tabId, target, selectionSeq).then((ack) => {
      if (!live) return;
      if (ack.tab_id !== tabId || ack.selection_seq !== selectionSeq || ack.target_rev <= 0) {
        setResult({ choice, rev: null, error: "保存目录确认已失效，请重新选择目录。" });
        return;
      }
      setResult({ choice, rev: target ? ack.target_rev : null, error: null });
    }).catch((reason: unknown) => {
      if (live) setResult({ choice, rev: null, error: snifferError(reason, "无法确认保存目录，请重新选择。") });
    });
    return () => {
      live = false;
      // 只撤销离开的授权；更大的选择序号保证旧撤销不能覆盖下一次选择。
      if (target) void sniffer.quickTarget(workspaceEpoch, tabId, null, ++nextSelectionSeq).catch(() => {});
    };
  }, [choice]);

  const current = result?.choice === choice ? result : undefined;
  return {
    confirmedTarget: current?.rev != null ? choice.target : null,
    targetRev: current?.rev ?? null,
    targetError: current?.error ?? null,
  };
}
