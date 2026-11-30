// 职责：串联检查器手动标签编辑及 AI 建议采纳。
// 输入：素材、当前库作用域与详情返回的标签。
// 输出：共享列表、原子增删、错误提示和标签树刷新。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { getAssetDetail } from "../api/ipc";
import { useUndo } from '../hooks/useUndoRedo';
import { editWithHistory } from '../lib/editHistory';
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";

export function useInspectorTags(id: string, initial: string[] | undefined, scopeEpoch: number, readScope: ScopeReader, refreshSidebar: () => void) {
  const history = useUndo();
  const [tags, setTags] = useState<string[]>(initial ?? []);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const locked = useRef(false);
  const mounted = useRef(false);
  const lastWriteInitial = useRef<string[] | undefined>(undefined);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useEffect(() => {
    if (initial && initial !== lastWriteInitial.current && !locked.current) setTags(initial);
  }, [initial]);

  async function edit(add: string[], remove: string[]) {
    const current = () => mounted.current && isCurrentScope(readScope, scopeEpoch);
    if (!initial || locked.current || !current()) return;
    locked.current = true;
    lastWriteInitial.current = initial;
    setBusy(true);
    setFailure("");
    try {
      if (history) await editWithHistory(history, [id], { field: "tags", add, remove });
      if (!current()) return;
      refreshSidebar();
      const detail = await getAssetDetail(id);
      if (current()) setTags(detail.tags);
    } catch {
      if (current()) setFailure("无法更新标签，请重试。");
    } finally {
      locked.current = false;
      if (current()) setBusy(false);
    }
  }
  return { tags, busy, failure, edit };
}
