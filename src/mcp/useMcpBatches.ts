// 职责：从主窗口事件同步近期 MCP 批次并协调本地撤销。
// 输入：Rust 批次事件与命令结果、素材库刷新回调。
// 输出：共享的最近批次、不可覆盖的错误提示和可重试撤销动作。
import { useCallback, useEffect, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { notify } from "../lib/notice";
import type { McpBatchSummary } from "../types/generated/McpBatchSummary";
import type { useUndoRedo } from '../hooks/useUndoRedo';
import type { ScopeReader } from '../lib/workspaceTabs';
import { mcp } from "./ipc";
import { latestUndoableBatch, mcpUndoAdvice } from "./configRules.mjs";

import { readBatchIds } from "../lib/mcpNotice";
const READ_KEY = "clipex.mcp.read-batches";
function loadRead() {
  try { return readBatchIds(localStorage.getItem(READ_KEY)); } catch { return new Set<string>(); }
}
const MAX_BATCHES = 20;

export function useMcpBatches(refreshLibrary: () => Promise<void>, history: ReturnType<typeof useUndoRedo>, readScope: ScopeReader) {
  const active = useRef({ history, readScope });
  active.current = { history, readScope };
  const [items, setItems] = useState<McpBatchSummary[] | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [eventError, setEventError] = useState(false);
  const [undoError, setUndoError] = useState<{ batchId: string; text: string } | null>(null);
  const [undoing, setUndoing] = useState<string | null>(null);
  const [subscription, setSubscription] = useState(0);
  const pendingUndo = useRef(false);
  const listRequest = useRef(0);
  const lastBatch = useRef<string | null>(null);

  const refresh = useCallback(async () => {
    const request = ++listRequest.current;
    setReadError(null);
    try {
      const batches = await mcp.listBatches();
      if (request === listRequest.current) setItems(batches);
    } catch (error) {
      if (request === listRequest.current) setReadError(`读取 MCP 整理历史失败：${errorText(error)}`);
    }
  }, []);

  const applyBatch = useCallback((batch: McpBatchSummary) => {
    const stamp = `${batch.batch_id}:${batch.undone}`;
    if (lastBatch.current === stamp) return;
    lastBatch.current = stamp;
    if (batch.undone) {
      setItems((list) => list?.map((item) => item.batch_id === batch.batch_id ? batch : item) ?? null);
      setUndoError((error) => error?.batchId === batch.batch_id ? null : error);
    } else {
      setItems((list) => [batch, ...(list ?? []).filter((item) => item.batch_id !== batch.batch_id)].slice(0, MAX_BATCHES));
    }
    void refresh();
    void refreshLibrary().catch((error: unknown) => notify(`刷新 MCP 整理后的素材库失败：${errorText(error)}`, "error"));
  }, [refresh, refreshLibrary]);

  useEffect(() => {
    let live = true;
    let unsubscribe: (() => void) | undefined;
    setEventError(false);
    void mcp.listen((batch) => { if (!live) return;
      const { history, readScope } = active.current;
      const { activeRootId, crossSearch } = readScope();
      const scope = history.at();
      if (batch.undone) history.forget(batch.batch_id);
      else if (batch.affected_count && ((!crossSearch && activeRootId && batch.root_ids.length === 1 && batch.root_ids[0] === activeRootId)
        || (crossSearch && batch.root_ids.length))) {
        history.record(scope, { id: batch.batch_id, label: batch.summary, undo: () => mcp.undo(batch.batch_id) });
      }
      applyBatch(batch); }).then((unlisten) => {
      if (!live) { unlisten(); return; }
      unsubscribe = unlisten;
      void refresh();
    }).catch(() => {
      if (!live) return;
      setEventError(true);
      void refresh();
    });
    return () => { live = false; unsubscribe?.(); listRequest.current++; };
  }, [applyBatch, refresh, subscription]);

  async function undo(batchId: string) {
    if (pendingUndo.current) return;
    pendingUndo.current = true;
    setUndoing(batchId);
    setUndoError(null);
    try {
      const scope = history.at();
      const batch = await history.exclusive(scope, () => mcp.undo(batchId));
      history.forget(batchId);
      applyBatch(batch);
      notify(`已撤销：${batch.summary}（不支持重做）`, "success", 2000);
    } catch (error) {
      setUndoError({ batchId, text: `撤销失败：${errorText(error)} ${mcpUndoAdvice(error)}` });
      void refresh();
    } finally {
      pendingUndo.current = false;
      setUndoing(null);
    }
  }

  function reload() {
    if (eventError) {
      setSubscription((value) => value + 1);
      void refreshLibrary().catch((error: unknown) => notify(`刷新素材库失败：${errorText(error)}`, "error"));
    } else void refresh();
  }

  const [read, setRead] = useState(loadRead);
  const dismiss = useCallback((id: string) => {
    setRead((old) => {
      const next = new Set([...old, id]);
      try { localStorage.setItem(READ_KEY, JSON.stringify([...next])); } catch { /* Session only. */ }
      return next;
    });
  }, []);
  const latest = latestUndoableBatch(items ?? []);
  const notice = latest && !read.has(latest.batch_id) ? latest : null;
  return { items, latest, notice, dismiss, readError, eventError, undoError, undoing, undo, reload };
}

export type McpBatches = ReturnType<typeof useMcpBatches>;
