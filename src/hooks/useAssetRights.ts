// 职责：读取当前素材的版权信息，按素材串行提交独立编辑，并隔离旧响应。
// 输入：素材 ID、用户对授权状态、来源字段与证书的编辑。
// 输出：已保存快照、当前来源编辑、保存状态和友好错误。
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { getAssetRights, saveAssetRights } from "../api/ipc";
import { notify } from "../lib/notice";
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import type { AssetRights } from "../types/generated/AssetRights";
import type { AssetRightsView } from "../types/generated/AssetRightsView";
import type { SaveAssetRightsRequest } from "../types/generated/SaveAssetRightsRequest";

export type RightsSource = Omit<SaveAssetRightsRequest, "asset_id" | "certificate_text">;
const EMPTY_SOURCE: RightsSource = {
  license_status: "unknown",
  source_platform: "",
  author_name: "",
  source_url: "",
  source_asset_id: "",
  license_label: "",
  downloaded_at: null,
};

function sourceOf(rights: AssetRights | null): RightsSource {
  if (!rights) return EMPTY_SOURCE;
  const { license_status, source_platform, author_name, source_url, source_asset_id, license_label, downloaded_at } = rights;
  return { license_status, source_platform, author_name, source_url, source_asset_id, license_label, downloaded_at };
}

const writes = new Map<string, Promise<void>>();

function queueWrite(id: string, write: () => Promise<void>) {
  const next = (writes.get(id) ?? Promise.resolve()).then(write);
  writes.set(id, next);
  void next.finally(() => { if (writes.get(id) === next) writes.delete(id); });
}

function saveError(error: unknown): string {
  if (error && typeof error === "object" && "message" in error && typeof error.message === "string") {
    return `版权信息保存失败：${error.message}`;
  }
  return "无法保存版权信息，请重试。";
}

// The inspector keys the editor by asset ID, so queued work always retains its original ID.
export function useAssetRights(id: string, scopeEpoch: number, readScope: ScopeReader) {
  const [view, setView] = useState<AssetRightsView | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [draft, setDraft] = useState<Partial<RightsSource>>({});
  const [pending, setPending] = useState(0);
  const [saveIssue, setSaveIssue] = useState("");
  const mounted = useRef(false);
  const current = useRef<AssetRights | null>(null);
  const edits = useRef<Partial<RightsSource>>({});
  const editRevisions = useRef(new Map<keyof RightsSource, number>());
  const queued = useRef(new Map<keyof RightsSource, number>());
  const nextRevision = useRef(0);

  const isVisible = useCallback(() => mounted.current && isCurrentScope(readScope, scopeEpoch), [readScope, scopeEpoch]);

  const submit = useCallback((patch: Partial<RightsSource>, certificateText?: string) => {
    const revisions = new Map((Object.keys(patch) as (keyof RightsSource)[]).map((key) => [key, editRevisions.current.get(key)]));
    if (isVisible()) {
      setPending((count) => count + 1);
      setSaveIssue("");
    }
    queueWrite(id, async () => {
      try {
        // Rebase on the latest persisted source fields, including edits from a sync pull.
        const latest = await getAssetRights(id);
        const next = await saveAssetRights({
          asset_id: id, ...sourceOf(latest.record), ...patch,
          ...(certificateText === undefined ? {} : { certificate_text: certificateText }),
        });
        current.current = next.record;
        const remaining = { ...edits.current };
        for (const [key, revision] of revisions) {
          if (editRevisions.current.get(key) === revision) {
            delete remaining[key];
            editRevisions.current.delete(key);
          }
        }
        edits.current = remaining;
        if (isVisible()) {
          setView(next);
          setDraft(remaining);
        }
      } catch (error) {
        if (isVisible()) setSaveIssue(saveError(error));
        else notify(saveError(error), "error");
      } finally {
        for (const [key, revision] of revisions) {
          if (queued.current.get(key) === revision) queued.current.delete(key);
        }
        if (isVisible()) setPending((count) => count - 1);
      }
    });
  }, [id, isVisible]);

  const saveField = useCallback((key: keyof RightsSource) => {
    const value = edits.current[key];
    const revision = editRevisions.current.get(key);
    if (value === undefined || revision === undefined || queued.current.get(key) === revision) return;
    queued.current.set(key, revision);
    submit({ [key]: value });
  }, [submit]);

  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      for (const key of Object.keys(edits.current) as (keyof RightsSource)[]) saveField(key);
    };
  }, [saveField]);

  useLayoutEffect(() => {
    let active = true;
    const valid = () => active && isVisible();
    void (writes.get(id) ?? Promise.resolve()).then(() => valid() ? getAssetRights(id) : null).then((rights) => {
      if (!valid() || rights === null) return;
      current.current = rights.record;
      setView(rights);
    }, () => {
      if (valid()) setLoadError(true);
    });
    return () => { active = false; };
  }, [id, isVisible, loadAttempt]);

  function change<K extends keyof RightsSource>(key: K, value: RightsSource[K]) {
    if (edits.current[key] === value) return;
    if (!queued.current.has(key) && sourceOf(current.current)[key] === value) {
      const remaining = { ...edits.current };
      delete remaining[key];
      editRevisions.current.delete(key);
      edits.current = remaining;
    } else {
      editRevisions.current.set(key, ++nextRevision.current);
      edits.current = { ...edits.current, [key]: value };
    }
    setDraft(edits.current);
  }

  function retryLoad() {
    setLoadError(false);
    setLoadAttempt((attempt) => attempt + 1);
  }

  return {
    view, source: { ...sourceOf(view?.record ?? null), ...draft }, loadError, retryLoad,
    pending: pending > 0, saveIssue, change, saveField,
    saveCertificate: (text: string) => submit({}, text),
  };
}
