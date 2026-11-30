// 职责：请求当前范围的封面，在范围切换时隐藏过期数据。
// 输入：活动库、子目录路径、索引刷新代次。
// 输出：对应当前范围的直属子目录卡片；不监听磁盘。
import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorText } from "../api/ipc";
import { notify } from "../lib/notice";
import type { SubfolderCover } from "../types/generated/SubfolderCover";
import type { Library } from "./useLibrary";

const EMPTY: SubfolderCover[] = [];
export function useSubfolderCovers(lib: Library, enabled: boolean) {
  const { rootId, folderRelPath, scopeEpoch, reloadToken, folders } = lib;
  const key = useMemo(() => ({ rootId, folderRelPath }), [rootId, folderRelPath, scopeEpoch, enabled]);
  const [result, setResult] = useState<{ key: typeof key; covers: SubfolderCover[] }>();
  useEffect(() => {
    if (!enabled || !key.rootId) return;
    let current = true;
    void invoke<SubfolderCover[]>("list_subfolder_covers", { rootId: key.rootId, folderRel: key.folderRelPath })
      .then((covers) => { if (current) setResult({ key, covers }); })
      .catch((error: unknown) => {
        if (!current) return;
        setResult({ key, covers: EMPTY });
        notify(`无法读取子文件夹封面：${errorText(error)}`, "error");
      });
    return () => { current = false; };
  }, [enabled, key, reloadToken, folders]);
  return enabled && result?.key === key ? result.covers : EMPTY;
}
