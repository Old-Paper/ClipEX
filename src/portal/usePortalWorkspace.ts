// 职责：协调素材网标签、归档偏好、Rust 状态和有序命令。
// 输入：已挂载库、活动库内路径、主窗口事件及用户操作。
// 输出：供标签条与非阻塞归档抽屉使用的工作区状态。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import type { Library } from "../hooks/useLibrary";
import { notify } from "../lib/notice";
import type { PortalContentKind } from "../types/generated/PortalContentKind";
import type { PortalDirectoryMemory } from "../types/generated/PortalDirectoryMemory";
import type { PortalInboxCount } from "../types/generated/PortalInboxCount";
import type { PortalMode } from "../types/generated/PortalMode";
import type { PortalSite } from "../types/generated/PortalSite";
import type { PortalTargets } from "../types/generated/PortalTargets";
import type { PortalWorkspaceView } from "../types/generated/PortalWorkspaceView";
import { portal } from "./ipc";
import {
  MAX_CUSTOM_SITES, pixabayHome, readCertificates, readCustomSites, readMode, readOpenTabs, readPixabayLanguage,
  readWebTags, saveCertificates, saveCustomSites, saveMode, saveOpenTabs, savePixabayLanguage, saveWebTags,
  type PixabayLanguage,
} from "./preferences";

const INITIAL: PortalWorkspaceView = {
  tabs: [], queue: [], sleeping: true, status: "sleeping", active_site_id: null,
  diagnostic: null, guard_process: null, mode: "archive",
};

type PortalLibrary = Pick<Library, "rootsLoaded" | "rootId" | "scopeEpoch" | "readScope" | "reloadToken"
  | "portalRevision" | "refreshPortalArchive">;

export function usePortalWorkspace(lib: PortalLibrary, counts: PortalInboxCount[] | null) {
  const { rootsLoaded, rootId, scopeEpoch, readScope, reloadToken, portalRevision, refreshPortalArchive } = lib;
  const [presets, setPresets] = useState<PortalSite[]>([]);
  const [customSites, setCustomSites] = useState(readCustomSites);
  const [openTabIds, setOpenTabIds] = useState(readOpenTabs);
  const [pixabayLanguage, setPixabayLanguage] = useState(readPixabayLanguage);
  const siteCatalog = [...presets.map((entry) => pixabayHome(entry, pixabayLanguage)), ...customSites];
  const openTabs = openTabIds.flatMap((id) => siteCatalog.find((entry) => entry.id === id) ?? []);
  const [site, setSite] = useState<PortalSite | null>(null);
  const [{ view, viewRevision }, setSnapshot] = useState({ view: INITIAL, viewRevision: 0 });
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [mode, setMode] = useState(readMode);
  const [includeWebTags, setWebTags] = useState(readWebTags);
  const [includeCertificate, setCertificate] = useState(readCertificates);
  const [memoryRevision, reviseMemory] = useState(0);
  const receivedIds = useRef(new Set<string>());
  const stateRequest = useRef(0);
  const ordered = useRef(Promise.resolve());
  const settingsReady = useRef(false);

  const sequence = useCallback(<T,>(operation: () => Promise<T>) => {
    const current = ordered.current.then(operation);
    ordered.current = current.then(() => {}, () => {});
    return current;
  }, []);

  const refresh = useCallback(async () => {
    const request = ++stateRequest.current;
    const next = await portal.state();
    if (request !== stateRequest.current) return;
    if (next.queue.some(({ id }) => !receivedIds.current.has(id))) setDrawerOpen(true);
    if (next.queue.length === 0 && receivedIds.current.size > 0) setDrawerOpen(false);
    receivedIds.current = new Set(next.queue.map(({ id }) => id));
    setSnapshot({ view: next, viewRevision: request });
  }, []);

  const latestStateRequest = useCallback(() => stateRequest.current, []);

  const command = useCallback(async (operation: () => Promise<void>) => {
    await sequence(operation);
    await refresh();
  }, [sequence, refresh]);

  const run = useCallback((operation: () => Promise<void>) => {
    void command(operation).catch((error: unknown) => notify(errorText(error), "error"));
  }, [command]);

  useEffect(() => {
    let live = true;
    const report = (error: unknown) => { if (live) notify(errorText(error), "error"); };
    void portal.sites().then((sites) => { if (live) setPresets(sites); }).catch(report);
    const listener = portal.changed((change) => {
      if (!live) return;
      if (change.notice) notify(change.notice, change.asset_id ? "success" : "info");
      if (change.root_id) void refreshPortalArchive(change.root_id).catch(report);
      void refresh().catch(report);
    });
    void listener.then(() => { if (live) return refresh(); }).catch(report);
    return () => {
      live = false;
      stateRequest.current++;
      void listener.then((stop) => stop()).catch(() => {});
    };
  }, [refresh, refreshPortalArchive]);

  const routingRootId = rootId ?? (counts?.length === 1 ? counts[0].root_id : null);
  const effectiveTargets = useMemo((): PortalTargets => ({
    fallback: routingRootId ? { root_id: routingRootId, rel_dir: "" } : null,
    audio: null, video: null, image: null,
  }), [routingRootId]);
  const portalOpened = site !== null;
  useEffect(() => {
    if (!rootsLoaded || (!portalOpened && !settingsReady.current)) return;
    settingsReady.current = true;
    void sequence(() => portal.settings(mode, effectiveTargets, includeWebTags, includeCertificate))
      .catch((error: unknown) => notify(errorText(error), "error"));
  }, [rootsLoaded, mode, effectiveTargets, includeWebTags, includeCertificate, sequence, portalOpened]);

  const [snapshot, setMemory] = useState<{
    rootId: string; epoch: number; revision: number; reloadToken: number; portalRevision: number;
    rows: PortalDirectoryMemory[] | null; error?: string;
  } | null>(null);
  useEffect(() => {
    if (!portalOpened || !routingRootId) return;
    let live = true;
    const key = { rootId: routingRootId, epoch: scopeEpoch, revision: memoryRevision, reloadToken, portalRevision };
    void portal.directoryMemory(routingRootId).then((rows) => {
      if (live && readScope().scopeEpoch === scopeEpoch) setMemory({ ...key, rows });
    }).catch((error: unknown) => {
      if (live && readScope().scopeEpoch === scopeEpoch) setMemory({ ...key, rows: null, error: errorText(error) });
    });
    return () => { live = false; };
  }, [portalOpened, routingRootId, scopeEpoch, memoryRevision, reloadToken, portalRevision, readScope]);
  const memoryCurrent = snapshot?.rootId === routingRootId && snapshot?.epoch === scopeEpoch
    && snapshot.revision === memoryRevision && snapshot.reloadToken === reloadToken
    && snapshot.portalRevision === portalRevision ? snapshot : null;
  const refreshMemory = () => reviseMemory((revision) => revision + 1);

  async function clearMemory(kind: PortalContentKind) {
    if (!routingRootId) return;
    try {
      await sequence(async () => {
        if (readScope().scopeEpoch !== scopeEpoch) return;
        await portal.clearDirectoryMemory(routingRootId, kind);
      });
      refreshMemory();
    } catch (error) { if (readScope().scopeEpoch === scopeEpoch) notify(errorText(error), "error"); }
  }

  function chooseWebTags(next: boolean) { saveWebTags(next); setWebTags(next); }
  function chooseCertificate(next: boolean) { saveCertificates(next); setCertificate(next); }
  function choosePixabayLanguage(next: PixabayLanguage) {
    savePixabayLanguage(next);
    setPixabayLanguage(next);
  }

  function chooseMode(next: PortalMode) {
    saveMode(next);
    setMode(next);
  }

  function addTab(id: string) {
    setOpenTabIds((ids) => {
      if (ids.includes(id)) return ids;
      const next = [...ids, id];
      saveOpenTabs(next);
      return next;
    });
  }

  function closeTab(id: string) {
    setOpenTabIds((ids) => {
      const next = ids.filter((entry) => entry !== id);
      saveOpenTabs(next);
      return next;
    });
    setSite((active) => active?.id === id ? null : active);
    if (id === "pixabay") run(() => portal.forget(id));
  }

  async function addSite(name: string, url: string) {
    if (customSites.length >= MAX_CUSTOM_SITES) throw new Error(`最多添加 ${MAX_CUSTOM_SITES} 个自定义站点。`);
    const validated = await portal.validate({ id: `custom-${crypto.randomUUID()}`, name: name.trim(), url: url.trim() });
    setCustomSites((sites) => {
      const next = [...sites, validated];
      saveCustomSites(next);
      return next;
    });
    addTab(validated.id);
  }

  function removeSite(id: string) {
    closeTab(id);
    setCustomSites((sites) => {
      const next = sites.filter((entry) => entry.id !== id);
      saveCustomSites(next);
      return next;
    });
    run(() => portal.forget(id));
  }

  return { siteCatalog, openTabs, openTabIds, addTab, closeTab, customSites, site, setSite, addSite, removeSite,
    view, viewRevision, latestStateRequest, drawerOpen, setDrawerOpen, mode, chooseMode,
    effectiveTargets, routingRootId, directoryMemory: memoryCurrent?.rows ?? null, memoryError: memoryCurrent?.error, clearMemory, refreshMemory,
    includeWebTags, chooseWebTags, includeCertificate, chooseCertificate, pixabayLanguage, choosePixabayLanguage,
    sequence, refresh, command, run };
}

export type PortalWorkspace = ReturnType<typeof usePortalWorkspace>;
