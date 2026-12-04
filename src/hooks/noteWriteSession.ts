// 职责：接入 Tauri 保存命令，并在本机 WebView 保存未提交的备注草稿。
// 输入：素材 ID、编辑状态与当前 WebView 的本地存储。
// 输出：可跨详情切换及窗口重建恢复的会话；不上传草稿。
import { upsertNote } from "../api/ipc";
import { createNoteWrites, type NoteDraft } from "./noteWrites";

const key = (id: string) => `clipex:note-draft:v1:${id}`;
const version = (value: unknown) => value === null || (typeof value === "number" && Number.isSafeInteger(value) && value >= 0);
const noteWrites = createNoteWrites(upsertNote, {
  load(id) {
    try {
      const raw = localStorage.getItem(key(id));
      if (raw === null) return null;
      const draft: NoteDraft = JSON.parse(raw);
      if (typeof draft.body !== "string" || !version(draft.updatedAt)) return null;
      const remote = draft.conflict;
      if (remote !== null && (remote?.status !== "conflict" || typeof remote.body !== "string" || !version(remote.updated_at))) return null;
      return draft;
    } catch {
      return null;
    }
  },
  update(id, draft) {
    try {
      if (draft) localStorage.setItem(key(id), JSON.stringify(draft));
      else localStorage.removeItem(key(id));
    } catch { /* Storage may be unavailable; retain the draft in memory. */ }
  },
});
export const openNoteSession = noteWrites.open;
export const waitForNoteWrite = noteWrites.wait;
