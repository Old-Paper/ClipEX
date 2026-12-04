// 职责：按素材串行保存备注，管理基线接力、冲突熔断和草稿处置。
// 输入：素材详情中的正文与基线、编辑动作以及生成的 IPC 契约。
// 输出：可订阅的编辑状态；切换素材时仍保留未落盘的两稿。
import type { NoteSaveResult } from "../types/generated/NoteSaveResult";
import type { NoteWriteResult } from "../types/generated/NoteWriteResult";

type Save = (id: string, body: string, expected: number | null) => Promise<NoteWriteResult>;
type OnSaved = (id: string, result: NoteSaveResult) => void;

export type NoteConflict = Extract<NoteWriteResult, { status: "conflict" }>;

type Phase = "idle" | "dirty" | "saving" | "saved" | "failed";
export interface NoteDraft {
  body: string;
  updatedAt: number | null;
  conflict: NoteConflict | null;
}
interface Snapshot extends NoteDraft {
  manual: boolean;
  phase: Phase;
  error: unknown;
}
interface DraftStorage {
  load(id: string): NoteDraft | null;
  update(id: string, draft: NoteDraft | null): void;
}

export function createNoteWrites(save: Save, storage?: DraftStorage) {
  const pending = new Map<string, NoteSession>();

  function open(id: string, body: string, updatedAt: number | null) {
    return pending.get(id) ?? createSession(id, body, updatedAt);
  }

  function createSession(id: string, body: string, updatedAt: number | null) {
    const existing = storage?.load(id);
    let state: Snapshot = existing
      ? { ...existing, manual: !existing.conflict, phase: "dirty", error: null }
      : { body, updatedAt, phase: "idle", conflict: null, manual: false, error: null };
    let revision = 0;
    let requested: { body: string; revision: number; overwrite: NoteConflict | null } | null = null;
    let writing: Promise<void> | undefined;
    const listeners = new Set<() => void>();

    function publish(patch: Partial<Snapshot>) {
      state = { ...state, ...patch };
      if (state.phase !== "idle" && state.phase !== "saved") {
        pending.set(id, session);
        if (patch.body !== undefined || patch.updatedAt !== undefined || patch.conflict !== undefined) {
          const { body, updatedAt, conflict } = state;
          storage?.update(id, { body, updatedAt, conflict });
        }
      } else if (pending.get(id) === session) {
        pending.delete(id);
        storage?.update(id, null);
      }
      listeners.forEach((listener) => listener());
    }

    function change(next: string) {
      if (state.body === next || (state.conflict && state.phase === "saving")) return;
      revision++;
      publish({ body: next, phase: "dirty", error: null });
    }

    async function drain(onSaved: OnSaved) {
      try {
        while (requested) {
          const { body: submitted, revision: sent, overwrite } = requested;
          requested = null;
          if (state.conflict !== overwrite) return;
          const expected = overwrite ? overwrite.updated_at : state.updatedAt;
          publish({ phase: sent === revision ? "saving" : "dirty", error: null });
          let result: NoteWriteResult;
          try {
            result = await save(id, submitted, expected);
          } catch (error) {
            requested = null;
            publish({ phase: "failed", error });
            return;
          }
          if (result.status === "conflict") {
            requested = null;
            publish({ conflict: result, phase: "dirty" });
            return;
          }
          // Only a successful local write may advance an already-edited draft's baseline.
          publish({
            updatedAt: result.updated_at,
            conflict: null,
            manual: false,
            phase: sent === revision ? "saved" : "dirty",
          });
          onSaved(id, result);
        }
      } finally {
        // Release the queue before yielding, so a microtask can't enqueue on a finished drain.
        writing = undefined;
      }
    }

    function flush(onSaved: OnSaved, explicit = false): Promise<void> | undefined {
      if (state.conflict || (state.manual && !explicit) || state.phase === "idle" || state.phase === "saved") return writing;
      if (state.phase === "saving" || (state.phase === "failed" && !explicit)) return writing;
      if (state.manual) publish({ manual: false });
      return enqueue(onSaved, null);
    }

    function enqueue(onSaved: OnSaved, overwrite: NoteConflict | null) {
      requested = { body: state.body, revision, overwrite };
      pending.set(id, session);
      return writing ??= Promise.resolve().then(() => drain(onSaved));
    }

    function resolve(action: "merge" | "overwrite" | "adopt", onSaved: OnSaved) {
      const remote = state.conflict;
      if (!remote || state.phase === "saving" || requested?.overwrite) return;
      // Keep both drafts on disk until the explicit overwrite actually succeeds.
      if (action === "overwrite") return enqueue(onSaved, remote);
      const { body: local } = state;
      revision++;
      if (action === "adopt") {
        publish({ body: remote.body, updatedAt: remote.updated_at, conflict: null, manual: false, phase: "idle" });
        return;
      }
      publish({
        body: `—— 我的草稿 ——\n${local}\n\n—— 最新版本 ——\n${remote.body}`,
        updatedAt: remote.updated_at,
        conflict: null,
        manual: true,
        phase: "dirty",
        error: null,
      });
    }

    const session = {
      snapshot: () => state,
      subscribe(listener: () => void) {
        listeners.add(listener);
        return () => { listeners.delete(listener); };
      },
      wait: () => writing,
      change,
      flush,
      resolve,
    };
    if (existing) pending.set(id, session);
    return session;
  }

  type NoteSession = ReturnType<typeof createSession>;
  return { open, wait: async (id: string) => { await pending.get(id)?.wait(); } };
}
