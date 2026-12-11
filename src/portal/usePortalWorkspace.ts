// 职责：订阅 Rust 浏览器快照、维护归档与常用站偏好。
// 输入：已挂载库、归档事件、主窗口操作和本机偏好。
// 输出：标签命令、待归档队列、目录记忆和直下目录偏好。
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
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
  bookmark, MAX_CUSTOM_SITES, orderSites, pixabayHome, readCertificates, readCustomSites, readDirectDefaults,
  readHiddenSites, readMode, readPixabayLanguage, readSitesOrder, readWebTags, saveCertificates, saveCustomSites,
  saveDirectDefaults, saveHiddenSites, saveMode, savePixabayLanguage, saveSitesOrder, saveWebTags, type PixabayLanguage,
} from "./preferences";
import { useBrowserTabs } from "./useBrowserTabs";
import { newerSnapshot } from "./viewportRules";

const INITIAL: PortalWorkspaceView = {
  tabs: [], queue: [], sleeping: true, status: "sleeping", active_tab_id: null, workspace_epoch: "", revision: 0,
  diagnostic: null, guard_process: null, mode: "archive",
};

type PortalLibrary = Pick<Library, "rootsLoaded" | "rootId" | "scopeEpoch" | "readScope" | "reloadToken"
  | "portalRevision" | "refreshPortalArchive">;
const report = (error: unknown) => notify(errorText(error), "error");

export function usePortalWorkspace(lib: PortalLibrary, counts: PortalInboxCount[] | null) {
  const { rootsLoaded, rootId, scopeEpoch, readScope, reloadToken, portalRevision, refreshPortalArchive } = lib;
  const [view, setView] = useState(INITIAL);
  const latest = useRef({ request: 0, view: INITIAL });
  const request = useRef(0);
  const life = useRef(0);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [mode, setMode] = useState(readMode);
  const [includeWebTags, setWebTags] = useState(readWebTags);
  const [includeCertificate, setCertificate] = useState(readCertificates);
  const [memoryRevision, reviseMemory] = useState(0);
  const [presets, setPresets] = useState<PortalSite[]>([]);
  const [customSites, setCustomSites] = useState(readCustomSites);
  const [sitesOrder, setSitesOrder] = useState(readSitesOrder);
  const [hiddenSites, setHiddenSites] = useState(readHiddenSites);
  const [pixabayLanguage, setPixabayLanguage] = useState(readPixabayLanguage);
  const [directDefaults, updateDirectDefaults] = useState(readDirectDefaults);
  const siteCatalog = orderSites([...presets.map((site) => pixabayHome(site, pixabayLanguage)), ...customSites], sitesOrder, hiddenSites);

  const currentSnapshot = useCallback(() => latest.current.view, []);
  const refresh = useCallback(async () => {
    const id = ++request.current;
    const generation = life.current;
    const next = await portal.state();
    const previous = latest.current;
    if (generation !== life.current) return next;
    if (id < previous.request || !newerSnapshot(previous.view, next)) return previous.view;
    latest.current = { request: id, view: next };
    const previousIds = new Set(previous.view.queue.map(({ id }) => id));
    if (next.queue.some(({ id }) => !previousIds.has(id))) setDrawerOpen(true);
    if (next.queue.length === 0 && previousIds.size > 0) setDrawerOpen(false);
    setView(next);
    return next;
  }, []);

  useEffect(() => {
    let live = true;
    const onError = (error: unknown) => { if (live) report(error); };
    void portal.sites().then((sites) => { if (live) setPresets(sites); }).catch(onError);
    const listener = portal.changed((change) => {
      if (!live) return;
      if (change.notice) notify(change.notice, change.asset_id ? "success" : "info");
      if (change.root_id) void refreshPortalArchive(change.root_id).catch(onError);
      void refresh().catch(onError);
    });
    void listener.then(() => { if (live) return refresh(); }).catch(onError);
    return () => {
      live = false;
      life.current++;
      void listener.then((stop) => stop()).catch(() => {});
    };
  }, [refresh, refreshPortalArchive]);

  const routingRootId = rootId ?? (counts?.length === 1 ? counts[0].root_id : null);
  const effectiveTargets = useMemo((): PortalTargets => ({
    fallback: routingRootId ? { root_id: routingRootId, rel_dir: "" } : null,
    audio: null, video: null, image: null,
  }), [routingRootId]);
  const settings = useRef({ mode, effectiveTargets, includeWebTags, includeCertificate });
  useLayoutEffect(() => {
    settings.current = { mode, effectiveTargets, includeWebTags, includeCertificate };
  }, [mode, effectiveTargets, includeWebTags, includeCertificate]);
  const applySettings = useCallback(() => {
    const options = settings.current;
    return portal.settings(options.mode, options.effectiveTargets, options.includeWebTags, options.includeCertificate);
  }, []);
  const tabs = useBrowserTabs(view, currentSnapshot, refresh, applySettings);
  const { sequence, opened } = tabs;
  const hasAwakeTabs = view.tabs.some((tab) => !tab.suspended);
  useEffect(() => {
    if (opened || !hasAwakeTabs || view.queue.length > 0) return;
    const timer = window.setTimeout(() => {
      const snap = currentSnapshot();
      if (!snap.workspace_epoch || snap.queue.length > 0 || !snap.tabs.some((tab) => !tab.suspended)) return;
      void sequence(async () => {
        await portal.suspendBackground(snap.workspace_epoch);
        await refresh();
      }).catch(() => {});
    }, 5 * 60 * 1000);
    return () => window.clearTimeout(timer);
  }, [opened, hasAwakeTabs, view.queue.length, currentSnapshot, sequence, refresh]);
  const settingsReady = useRef(false);
  useEffect(() => {
    if (!rootsLoaded || (!opened && !settingsReady.current)) return;
    settingsReady.current = true;
    void sequence(applySettings).catch(report);
  }, [rootsLoaded, mode, effectiveTargets, includeWebTags, includeCertificate, sequence, opened, applySettings]);

  const [memory, setMemory] = useState<{
    rootId: string; epoch: number; revision: number; reloadToken: number; portalRevision: number;
    rows: PortalDirectoryMemory[] | null; error?: string;
  } | null>(null);
  useEffect(() => {
    if (!opened || !routingRootId) return;
    let live = true;
    const key = { rootId: routingRootId, epoch: scopeEpoch, revision: memoryRevision, reloadToken, portalRevision };
    void portal.directoryMemory(routingRootId).then((rows) => {
      if (live && readScope().scopeEpoch === scopeEpoch) setMemory({ ...key, rows });
    }).catch((error: unknown) => {
      if (live && readScope().scopeEpoch === scopeEpoch) setMemory({ ...key, rows: null, error: errorText(error) });
    });
    return () => { live = false; };
  }, [opened, routingRootId, scopeEpoch, memoryRevision, reloadToken, portalRevision, readScope]);
  const memoryCurrent = memory?.rootId === routingRootId && memory.epoch === scopeEpoch
    && memory.revision === memoryRevision && memory.reloadToken === reloadToken
    && memory.portalRevision === portalRevision ? memory : null;
  const refreshMemory = () => reviseMemory((revision) => revision + 1);

  async function clearMemory(kind: PortalContentKind) {
    if (!routingRootId) return;
    try {
      await sequence(async () => {
        if (readScope().scopeEpoch === scopeEpoch) await portal.clearDirectoryMemory(routingRootId, kind);
      });
      refreshMemory();
    } catch (error) { if (readScope().scopeEpoch === scopeEpoch) report(error); }
  }

  async function addSite(name: string, url: string) {
    if (customSites.length >= MAX_CUSTOM_SITES) throw new Error(`最多添加 ${MAX_CUSTOM_SITES} 个自定义站点。`);
    const site = bookmark(await portal.validate({ id: `custom-${crypto.randomUUID()}`, name: name.trim(), url: url.trim() }));
    if (!site) throw new Error("常用站点必须使用公开 HTTPS 地址。");
    const next = [...customSites, site];
    saveCustomSites(next);
    setCustomSites(next);
  }

  function removeSite(id: string) {
    const next = customSites.filter((site) => site.id !== id);
    if (next.length !== customSites.length) { saveCustomSites(next); setCustomSites(next); }
    else {
      const hidden = [...new Set([...hiddenSites, id])];
      saveHiddenSites(hidden);
      setHiddenSites(hidden);
    }
  }

  function moveSite(id: string, direction: -1 | 1) {
    const ids = siteCatalog.map((site) => site.id);
    const index = ids.indexOf(id);
    const to = index + direction;
    if (index < 0 || to < 0 || to >= ids.length) return;
    [ids[index], ids[to]] = [ids[to], ids[index]];
    saveSitesOrder(ids);
    setSitesOrder(ids);
  }

  function setDirectDefault(root: string, relDir: string | null) {
    const next = { ...directDefaults, [root]: relDir ?? "" };
    if (relDir === null) delete next[root];
    saveDirectDefaults(next);
    updateDirectDefaults(next);
  }

  function chooseWebTags(next: boolean) { saveWebTags(next); setWebTags(next); }
  function chooseCertificate(next: boolean) { saveCertificates(next); setCertificate(next); }
  function choosePixabayLanguage(next: PixabayLanguage) { savePixabayLanguage(next); setPixabayLanguage(next); }
  function chooseMode(next: PortalMode) { saveMode(next); setMode(next); }
  function resetSites() { saveHiddenSites([]); setHiddenSites([]); }
  const command = async (operation: () => Promise<void>) => { await sequence(operation); await refresh(); };
  const run = (operation: () => Promise<void>) => { void command(operation).catch(report); };

  return { ...tabs, view, refresh, command, run, drawerOpen, setDrawerOpen, mode, chooseMode,
    effectiveTargets, routingRootId, directoryMemory: memoryCurrent?.rows ?? null, memoryError: memoryCurrent?.error,
    clearMemory, refreshMemory, includeWebTags, chooseWebTags, includeCertificate, chooseCertificate,
    pixabayLanguage, choosePixabayLanguage, siteCatalog, customSites, addSite, removeSite, moveSite, resetSites,
    directDefaults, setDirectDefault };
}

export type PortalWorkspace = ReturnType<typeof usePortalWorkspace>;
