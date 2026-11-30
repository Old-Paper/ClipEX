// 职责：按素材串行执行备注写入，保留未成功写入的最新草稿。
// 输入：素材 ID、正文及生成的 NoteSaveResult IPC 回执。
// 输出：可等待的写入队列及按素材读取的待保存草稿。
import { upsertNote } from "../api/ipc";
import type { NoteSaveResult } from "../types/generated/NoteSaveResult";

const writes = new Map<string, Promise<NoteSaveResult>>();
const drafts = new Map<string, { body: string }>();

export function rememberNoteDraft(id: string, body: string) {
  const draft = { body };
  drafts.set(id, draft);
  return draft;
}

export function pendingNoteDraft(id: string) {
  return drafts.get(id)?.body;
}

export async function waitForNoteWrite(id: string) {
  await writes.get(id)?.catch(() => undefined);
}

export function writeNote(id: string, draft: { body: string }) {
  const write = waitForNoteWrite(id).then(() => upsertNote(id, draft.body));
  writes.set(id, write);
  void write.then(() => {
    if (drafts.get(id) === draft) drafts.delete(id);
  }, () => undefined).finally(() => {
    if (writes.get(id) === write) writes.delete(id);
  });
  return write;
}
