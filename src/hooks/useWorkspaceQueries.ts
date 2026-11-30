// 职责：加载当前作用域的目录树和全局标签计数，并丢弃过期返回。
// 输入：活动素材库、搜索范围、实时 scopeEpoch 读取器。
// 输出：仅与当前作用域匹配的树和计数，带可等待的刷新动作。
import { useCallback, useEffect, useRef, useState } from "react";
import { errorText, listFolders, listTags } from "../api/ipc";
import { notify } from "../lib/notice";
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import type { FolderNode } from "../types/generated/FolderNode";
import type { TagSummary } from "../types/generated/TagSummary";

const EMPTY_FOLDERS: FolderNode[] = [];
const EMPTY_TAGS: TagSummary[] = [];

export function useWorkspaceQueries(scopeEpoch: number, readScope: ScopeReader, onFolders: (nodes: FolderNode[]) => void) {
  const [folders, setFolders] = useState<{ epoch: number; list: FolderNode[] }>();
  const [tags, setTags] = useState<{ epoch: number; list: TagSummary[] }>();
  const folderRequest = useRef(0);
  const tagRequest = useRef(0);

  const refreshFolders = useCallback(async () => {
    const { activeRootId, scopeEpoch: epoch } = readScope();
    const req = ++folderRequest.current;
    const valid = () => req === folderRequest.current && isCurrentScope(readScope, epoch);
    if (activeRootId === null) return;
    try {
      const list = await listFolders(activeRootId);
      if (!valid()) return;
      setFolders({ epoch, list });
      onFolders(list);
    } catch (error) {
      if (valid()) notify(`读取子文件夹失败：${errorText(error)}`, "error");
    }
  }, [readScope, onFolders]);

  const refreshTags = useCallback(async () => {
    const { activeRootId, crossSearch, scopeEpoch: epoch } = readScope();
    const req = ++tagRequest.current;
    const valid = () => req === tagRequest.current && isCurrentScope(readScope, epoch);
    try {
      const list = await listTags(crossSearch ? null : activeRootId);
      if (valid()) setTags({ epoch, list });
    } catch (error) {
      if (valid()) notify(`读取标签失败：${errorText(error)}`, "error");
    }
  }, [readScope]);

  useEffect(() => {
    void refreshFolders();
    void refreshTags();
    return () => { folderRequest.current++; tagRequest.current++; };
  }, [scopeEpoch, refreshFolders, refreshTags]);

  return {
    folders: folders?.epoch === scopeEpoch ? folders.list : EMPTY_FOLDERS,
    tags: tags?.epoch === scopeEpoch ? tags.list : EMPTY_TAGS,
    refreshFolders, refreshTags,
  };
}
