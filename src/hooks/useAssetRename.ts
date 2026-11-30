// 职责：协调四种改名入口与一次磁盘提交，向撤销栈暴露成功回调。
// 输入：当前库范围、在线卡片与改名成功通知。
// 输出：同源编辑会话、提交和取消操作。
import { invoke } from "@tauri-apps/api/core";
import { createContext, useContext, useLayoutEffect, useRef, useState } from "react";
import { assetNameError, splitAssetName } from "../lib/assetRename";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { ScopeReader } from "../lib/workspaceTabs";
import type { useUndoRedo } from './useUndoRedo';
import { cancelHover } from "../preview/engine";

export type RenamePlace = "browse" | "inbox" | "inspector";
export type Renamed = (assetId: string, oldName: string, newName: string) => void;
type Session = { assetId: string; oldName: string; place: RenamePlace; serial: number };

function renameError(error: unknown) {
  const code = (error as { code?: string } | null)?.code;
  switch (code) {
    case "destination_exists": return "同目录下已有同名文件或文件夹。";
    case "invalid_asset_name": return "文件名无效，请检查主名。";
    case "asset_rename_stale": return "素材已离线或文件名已变化，请刷新后重试。";
    case "scan_busy": case "folder_busy": case "guard_paused": return "磁盘正在忙或操作暂停，请稍后重试。";
    case "folder_rollback_failed": return "未能恢复原路径，请检查磁盘后重新扫描。";
    default: return "无法重命名。请检查文件是否正在使用。";
  }
}

export function useAssetRename(scope: number, readScope: ScopeReader, onRenamed: Renamed, history: ReturnType<typeof useUndoRedo>) {
  const [session, setSession] = useState<Session | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const current = useRef<Session | null>(null);
  const saving = useRef(false);
  const serial = useRef(0);
  const callback = useRef(onRenamed);
  callback.current = onRenamed;
  const cancel = () => {
    current.current = null;
    setSession(null);
    setError(null);
  };
  useLayoutEffect(() => { cancel(); }, [scope]);
  const start = (card: AssetCardView, place: RenamePlace) => {
    if (saving.current || !card.file_name) return false;
    if (current.current?.assetId === card.asset_id && current.current.place === place) return true;
    cancelHover();
    const value = { assetId: card.asset_id, oldName: card.file_name, place, serial: ++serial.current };
    current.current = value;
    setError(null);
    setSession(value);
    return true;
  };
  const save = async (value: Session, newStem: string) => {
    if (saving.current || current.current !== value || readScope().scopeEpoch !== scope) return;
    const { stem, extension } = splitAssetName(value.oldName);
    if (newStem === stem) { cancel(); return; }
    const invalid = assetNameError(newStem, extension);
    if (invalid) { setError(invalid); return; }
    saving.current = true;
    setBusy(true);
    setError(null);
    try {
      const change = (expectedName: string, stem: string) => invoke<string>("rename_asset", {
        assetId: value.assetId, expectedName, newStem: stem,
      });
      const result = await history.exclusive(scope, async () => {
        const after = await change(value.oldName, newStem);
        if (after !== value.oldName) history.record(scope, {
          label: "素材改名", undo: () => change(after, stem), redo: () => change(value.oldName, newStem),
        });
        return after;
      });
      if (current.current === value) cancel();
      if (history.at() === scope && result !== value.oldName) callback.current(value.assetId, value.oldName, result);
    } catch (err) {
      if (current.current === value && readScope().scopeEpoch === scope) setError(renameError(err));
    } finally {
      saving.current = false;
      setBusy(false);
    }
  };
  return { session, busy, error, start, save, cancel };
}

export const AssetRenameContext = createContext<ReturnType<typeof useAssetRename> | null>(null);
export const useAssetRenameContext = () => useContext(AssetRenameContext);
