// 职责：组装工具栏、三栏素材界面、设置与全局单例预览层。
// 输入：素材库、分页、快捷键与设置开关。
// 输出：三栏暗色界面；唯一的媒体元素由 MediaStage 持有。
import { useCallback, useLayoutEffect, useMemo, useState, type ComponentProps } from "react";
import { listTrash } from "./api/ipc";
import { CommandPaletteHost, ExternalDropHelp, ExternalDropNotice, GuardedToolbar, NoticeBar } from "./components/AppStatus";
import { SelectionActionBar } from "./components/SelectionActionBar";
import { MediaEngineNavigation } from "./components/MediaEngineLink";
import { IndexProgress } from "./components/IndexProgress";
import { AssetGrid } from "./components/AssetGrid";
import { CardMenu, type MenuTarget } from "./components/CardMenu";
import { FilterBar } from "./components/FilterBar";
import { InboxPane } from "./components/InboxPane";
import { Inspector } from "./components/Inspector";
import type { SettingsTab } from "./components/SettingsModal";
import { Sidebar, type FolderMenuTarget } from "./components/Sidebar";
import { AiSearchPanel } from "./ai/AiSearchPanel";
import { AssetBrowseHeader } from "./components/SubfolderStrip";
import { useCoverDrop } from "./hooks/useCoverDrop";
import { useSubfolderCovers } from "./hooks/useSubfolderCovers";
import { useSubfolderPreference } from "./hooks/useSubfolderPreference";
import { SUBFOLDERS_EXPANDED_KEY } from "./lib/subfolderPreferences";
import { LazyOnboardingDialog, LazyPortalWorkspacePane, LazyQuickLook, LazyTrashView } from "./components/AppLazy";
import { TrashConfirm } from "./components/TrashConfirm";
import { WorkspaceTabBar } from "./components/WorkspaceTabBar";
import { AssetRenameContext, useAssetRename } from "./hooks/useAssetRename";
import { useSceneZoom } from "./hooks/useSceneZoom";
import { UndoContext } from './hooks/useUndoRedo';
import { useAssetEdits } from "./hooks/useAssetEdits";
import { useCopyrightEdits } from "./hooks/useCopyrightEdits";
import { useAssetPages } from "./hooks/useAssetPages";
import { useAiSearch } from "./ai/useAiSearch";
import { useAssetSelection } from "./hooks/useAssetSelection";
import { parentPath } from "./lib/folderSidebar";
import { useExternalDrop } from "./hooks/useExternalDrop";
import { useFolderActions } from "./hooks/useFolderActions";
import { useBrowsePreferences } from "./hooks/useBrowsePreferences";
import { useHotkeys } from "./hooks/useHotkeys";
import { INBOX_PATH, useInboxCounts, useInboxOrganizer } from "./hooks/useInboxOrganizer";
import { useLibrary } from "./hooks/useLibrary";
import { baseName, isTypingTarget } from "./lib/media";
import { McpUndoBar } from "./mcp/McpUndoBar";
import { usePortalWorkspace } from "./portal/usePortalWorkspace";
import { cancelHover, openQuickLook, stopAllPreview } from "./preview/engine";
import { useSelectedPreview } from "./hooks/useSelectedPreview";
import { MediaStage } from "./preview/MediaStage";
import { useOnboarding } from "./onboarding/useOnboarding";

export default function App() {
  const lib = useLibrary();
  const onboarding = useOnboarding(lib.rootsReady ? lib.roots.length : null, lib.scanAfterOnboarding);
  const { preferences, setPreferences } = useBrowsePreferences();
  const { sort, layout, card: cardVisibility } = preferences;
  const counts = useInboxCounts(lib);
  const portal = usePortalWorkspace(lib, counts);
  const { opened, leave } = portal;
  const actions = useFolderActions(lib);
  const [trashOpen, setTrashOpen] = useState(false);
  const drop = useExternalDrop(lib, !onboarding.open);
  const inbox = useInboxOrganizer(lib, opened || trashOpen);
  const { rootId, folderRelPath, includeSubfolders, queryFilters, crossSearch, scopeEpoch, readScope } = lib;
  const filters = useMemo(() => ({
    root_id: crossSearch ? null : rootId,
    folder_rel_path: crossSearch || lib.rightsAcrossFolders ? null : folderRelPath,
    include_subfolders: includeSubfolders || crossSearch || lib.rightsAcrossFolders,
    sort_field: sort.field, sort_dir: sort.dir,
    ...queryFilters,
  }), [rootId, folderRelPath, includeSubfolders, queryFilters, crossSearch, lib.rightsAcrossFolders, sort]);
  const aiSearch = useAiSearch(lib, filters, !opened && !trashOpen, preferences.sortExplicit === true);
  const { pages } = aiSearch;
  const folders = useSubfolderCovers(lib, !crossSearch && !trashOpen && !opened);
  const [expanded, setExpanded] = useSubfolderPreference(SUBFOLDERS_EXPANDED_KEY);
  const coverDrop = useCoverDrop(lib, !crossSearch && !trashOpen && !opened);
  const inboxFilters = useMemo(() => ({ root_id: rootId, folder_rel_path: INBOX_PATH, include_subfolders: false, media_type: null }), [rootId]);
  const inboxPages = useAssetPages(inboxFilters, lib.reloadToken, scopeEpoch, readScope, inbox.open,
    undefined, undefined, undefined, lib.portalBrowseRevision + lib.indexRevision);
  const { onSetCopyright, savingCopyright, copyrightRevision } = useCopyrightEdits(pages, inboxPages);
  const browseSelection = useAssetSelection(pages, lib.indexRevision + lib.portalBrowseRevision + copyrightRevision, scopeEpoch, readScope);
  const inboxSelection = useAssetSelection(inboxPages, lib.indexRevision + lib.portalBrowseRevision + copyrightRevision, scopeEpoch, readScope);
  const browseEdits = useAssetEdits(pages, filters, lib.refreshTags, scopeEpoch, readScope, lib.history);
  const inboxEdits = useAssetEdits(inboxPages, inboxFilters, lib.refreshTags, scopeEpoch, readScope, lib.history);
  const [lane, setLane] = useState<"browse" | "inbox">("browse");
  const inboxActive = inbox.open && lane === "inbox";
  const { card, select, idList, copyrightIds, cancelMulti, selectAll } = inboxActive ? inboxSelection : browseSelection;
  const activePages = inboxActive ? inboxPages : pages;
  const edits = inboxActive ? inboxEdits : browseEdits;
  const closeInbox = () => {
    if (inboxActive) stopAllPreview();
    inbox.close();
    setLane("browse");
    setScrollTarget(null);
  };
  const [scrollTarget, setScrollTarget] = useState<{ id: string } | null>(null);

  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [noteFocus, setNoteFocus] = useState<{ id: string } | null>(null);
  const [folderMenu, setFolderMenu] = useState<FolderMenuTarget | null>(null);
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [settingsTab, setSettingsTab] = useState<SettingsTab | null>(null);
  const { thumbSize, setThumbSize, root } = useSceneZoom(!opened && !trashOpen && !settingsTab && !onboarding.open, inboxActive ? "inbox" : "browse");
  useLayoutEffect(() => {
    if (root.current) root.current.inert = onboarding.open;
  }, [onboarding.open, root]);
  const [detailVersion, bumpDetail] = useState(0);
  const rename = useAssetRename(scopeEpoch, readScope, (id, _oldName, newName) => {
    pages.patch([id], { file_name: newName });
    inboxPages.patch([id], { file_name: newName });
    pages.reconcile();
    inboxPages.reconcile();
    bumpDetail((n) => n + 1);
  }, lib.history);
  useLayoutEffect(() => {
    setFolderMenu(null);
    setTrashOpen(false);
    setLane("browse");
    setMenu(null);
    setNoteFocus(null);
    setScrollTarget(null);
  }, [scopeEpoch]);

  function gridActions(next: "browse" | "inbox"): Pick<ComponentProps<typeof AssetGrid>, "lane" | "selectedIds" | "onMarqueeStart" | "onClearSelection" | "onMarquee" | "scrollTarget" | "onSelect" | "onOpen" | "onMenu"> {
    const selection = next === "inbox" ? inboxSelection : browseSelection;
    return {
      lane: next,
      selectedIds: selection.selectedIds,
      onMarqueeStart() { setLane(next); selection.stopSelectAll(); },
      onClearSelection: selection.clear, onMarquee: selection.marquee,
      scrollTarget: (next === "inbox") === inboxActive ? scrollTarget : null,
      onSelect(item, modifiers) { setLane(next); selection.click(item, modifiers); },
      onOpen(item) { setLane(next); selection.select(item.asset_id); openQuickLook(item); },
      onMenu(item, x, y) {
        setLane(next);
        if (!selection.selectedIds.has(item.asset_id)) selection.select(item.asset_id);
        setMenu({ card: item, x, y });
      },
    };
  }
  const closeMenu = useCallback(() => setMenu(null), []);
  const openPortal = () => {
    if (menu || settingsTab || onboarding.open) return;
    stopAllPreview();
    portal.enter();
  };
  const toggleTrash = useCallback(() => {
    closeMenu();
    cancelHover();
    setTrashOpen((open) => !open);
  }, [closeMenu]);
  const leaveTrash = useCallback(() => setTrashOpen(false), []);

  const { previewIds, selectedPreview, navigateSelected } = useSelectedPreview(idList, activePages.items, scopeEpoch, readScope);
  const scrollTo = useCallback((id: string) => setScrollTarget({ id }), []);
  const focusTag = () => {
      if (!idList.length) return false;
      setInspectorOpen(true);
      requestAnimationFrame(() => document.querySelector<HTMLInputElement>("[data-asset-tag-input]")?.focus());
      return true;
  };
  const navigate = useHotkeys({
    items: activePages.items, navigateSelected,
    selectedId: card?.asset_id ?? null,
    ids: idList, lane: inboxActive ? "inbox" : "browse", history: lib.history,
    extend: (item) => (inboxActive ? inboxSelection : browseSelection).click(item, { ctrlKey: false, shiftKey: true }),
    parent: () => { if (rootId && folderRelPath) lib.selectFolder(rootId, parentPath(folderRelPath)); },
    refresh: () => { activePages.reconcile(); void lib.refreshTags(); void lib.refreshFolders(); bumpDetail((n) => n + 1); },
    trashAssets: actions.trashAssets, trashFolder: actions.folderActions.trash,
    focusTag,
    select,
    scrollTo,
    rate: (rating) => {
      if (!idList.length) return false;
      void edits.onRate(idList, rating);
      return true;
    },
    focusNote: () => {
      if (!card || idList.length !== 1) return false;
      setInspectorOpen(true);
      setNoteFocus({ id: card.asset_id });
      return true;
    },
    cancelMulti: () => {
      if (cancelMulti()) return true;
      if (inbox.open) { closeInbox(); return true; }
      return false;
    },
    selectAll,
    rename: () => !!card && idList.length === 1 && rename.start(card, inspectorOpen ? "inspector" : inboxActive ? "inbox" : "browse"),
    menuOpen: folderMenu !== null || opened || trashOpen || menu !== null || settingsTab !== null || onboarding.open,
  });
  const openEngineSettings = useCallback(() => { stopAllPreview(); setSettingsTab("preview"); }, []);
  const commonGrid = {
    hasRoots: lib.roots.length > 0, rootsLoaded: lib.rootsLoaded, scanning: lib.scanning !== null,
    thumbSize, layout, cardVisibility, thumbsRoot: lib.thumbsRoot, onAddFolder: () => void lib.addFolder(),
  };
  const mainDrop = !crossSearch && !lib.rightsAcrossFolders && rootId ? inbox.target({ rootId, folderPath: folderRelPath }, "main") : undefined;
  const inboxCount = counts?.find(({ root_id }) => root_id === rootId)?.count ?? null;

  return (
    <MediaEngineNavigation.Provider value={openEngineSettings}>
    <UndoContext.Provider value={lib.history}>
    <AssetRenameContext.Provider value={rename}>
    <div ref={root}
      className="flex h-screen flex-col overflow-hidden bg-ink-0 text-zinc-200"
      onContextMenu={(e) => {
        if (!isTypingTarget(e.target)) e.preventDefault();
      }}
    >
      <WorkspaceTabBar {...lib} opened={opened} onEnter={openPortal} onLeave={leave} />
      {opened && <LazyPortalWorkspacePane workspace={portal} lib={lib}
        openNetworkSettings={() => { leave(); setSettingsTab("network"); }} />}
      <div className={opened ? "hidden" : "flex min-h-0 flex-1 flex-col"}>
      <GuardedToolbar
        lib={lib}
        semanticSearch={aiSearch.semantic}
        browsePreferences={preferences}
        onBrowsePreferences={setPreferences}
        thumbSize={thumbSize}
        onThumbSize={setThumbSize}
        inbox={{ count: inboxCount, open: inbox.open, enabled: inboxCount !== null && !trashOpen,
          toggle: () => inbox.open ? closeInbox() : inbox.toggle() }}
        inspectorOpen={inspectorOpen}
        onToggleInspector={() => setInspectorOpen((v) => !v)}
        settingsTab={settingsTab}
        onOpenSettings={(tab) => { closeMenu(); setSettingsTab(tab); }}
        onCloseSettings={() => setSettingsTab(null)}
        onReopenOnboarding={() => { stopAllPreview(); leave(); setSettingsTab(null); onboarding.reopen(); }}
      />
      <div className="flex min-h-0 flex-1">
        <Sidebar popup={folderMenu} setPopup={setFolderMenu} key={rootId ?? "empty"} lib={lib} dropTarget={drop.target} trashOpen={trashOpen} assetDrop={coverDrop.highlight} inboxDrop={inbox.target}
          onToggleTrash={toggleTrash} onLeaveTrash={leaveTrash} folderActions={actions.folderActions} />
        <InboxPane onClose={closeInbox} dragging={inbox.dragging} grid={inbox.open ? { ...commonGrid, ...gridActions("inbox"), pages: inboxPages,
          onInboxPointerDown: inbox.start } : null}>
        <main className="relative flex min-w-0 flex-1 flex-col bg-ink-0" aria-label={trashOpen ? "回收站" : "浏览素材"}
          {...mainDrop} data-inbox-main-drop-target={mainDrop ? "" : undefined}
          data-import-workspace={trashOpen ? undefined : ""}>
          {trashOpen ? (
            <LazyTrashView load={listTrash} onRestore={actions.restore} onPurge={actions.purge} onClear={actions.clear} />
          ) : (
            <>
              <FilterBar lib={lib} aiSearch={aiSearch} />
              <div className="min-h-0 flex-1">
                <AssetGrid {...commonGrid} {...gridActions("browse")} pages={pages} onBrowsePointerDown={coverDrop.start}
                  header={<AssetBrowseHeader onFolderMenu={setFolderMenu} lib={lib} folders={folders} total={pages.total} thumbSize={thumbSize}
                     searchStatus={<AiSearchPanel search={aiSearch.semantic} onOpenAiSettings={() => setSettingsTab("ai")} />}
                     expanded={expanded} onToggle={() => setExpanded((value) => !value)} inboxDrop={inbox.target} highlight={coverDrop.highlight} />} />
              </div>
            </>
          )}
          {!trashOpen && <SelectionActionBar ids={idList} copyrightIds={copyrightIds} savingCopyright={savingCopyright} onRate={edits.onRate} onFocusTag={focusTag} onSetCopyright={onSetCopyright} onTrash={actions.trashAssets} onCancel={cancelMulti} />}
          {!trashOpen && <ExternalDropHelp />}
          {mainDrop?.["data-inbox-drop-active"] && <div className="pointer-events-none absolute inset-1 z-10 flex animate-fade-in items-start justify-center rounded-[10px] bg-sky-400/[0.05] pt-12 ring-2 ring-inset ring-sky-400/70">
            <span data-inbox-drop-indicator className="animate-pop-up rounded-full border border-line-strong bg-ink-3 px-3.5 py-1.5 text-[12px] text-sky-100 shadow-float">
              移动到 {folderRelPath ? baseName(folderRelPath) : "库根目录"}
            </span>
          </div>}
        </main>
        </InboxPane>
        {inspectorOpen && !trashOpen && (
          <Inspector key={scopeEpoch}
            scopeEpoch={scopeEpoch}
            readScope={readScope}
            card={card}
            thumbsRoot={lib.thumbsRoot}
            selectedIds={idList}
            tags={lib.tags}
            reloadToken={lib.reloadToken + lib.portalBrowseRevision + lib.indexRevision + detailVersion}
            onCancelMulti={cancelMulti}
            onColor={lib.setColorLab}
            noteFocus={noteFocus} onSetCopyright={onSetCopyright} savingCopyright={savingCopyright}
            {...edits}
          />
        )}
      </div>
      <MediaStage />
      <LazyQuickLook selectedIds={previewIds} items={activePages.items} onNavigate={navigate} tags={lib.tags} onTagsChanged={edits.onTagsChanged} />
      <CommandPaletteHost disabled={onboarding.open || settingsTab !== null} lib={lib} portalOpened={opened} portalHasAwakeTabs={portal.view.tabs.some((t) => !t.suspended)} layout={layout} inspectorOpen={inspectorOpen} onOpenPortal={openPortal} onLeavePortal={leave} onSuspendPortal={portal.suspendBackground} onToggleLayout={() => setPreferences((p) => ({ ...p, layout: p.layout === "grid" ? "list" : "grid" }))} onToggleInspector={() => setInspectorOpen((v) => !v)} onToggleTrash={toggleTrash} onOpenSettings={(tab) => { closeMenu(); leave(); setSettingsTab(tab); }} />
      <TrashConfirm />
      {menu && <CardMenu target={menu} ids={idList} lib={lib} onClose={closeMenu} onQuickLook={selectedPreview}
        copyrightIds={copyrightIds} onSetCopyright={onSetCopyright} savingCopyright={savingCopyright}
        onRename={(item) => rename.start(item, inboxActive ? "inbox" : "browse")} onRate={edits.onRate}
        onTag={focusTag} onTrash={actions.trashAssets} refresh={() => { activePages.reconcile(); void lib.refreshTags(); bumpDetail((n) => n + 1); }} />}
      </div>
      <McpUndoBar batches={lib.mcpBatches} onOpenHistory={() => {
        closeMenu();
        leave();
        setSettingsTab("mcp");
      }} />
      <IndexProgress foreground={lib.foregroundLock} />
      <NoticeBar inline={opened} />
      {!opened && drop.hint && <ExternalDropNotice hint={drop.hint} />}
    </div>
    {onboarding.open && <LazyOnboardingDialog settings={onboarding.settings} readError={onboarding.readError}
      onReload={onboarding.reload} mount={lib.mountForOnboarding} onDismiss={onboarding.dismiss}
      onSync={() => { onboarding.dismiss(); setSettingsTab("sync"); }} />}
    </AssetRenameContext.Provider>
    </UndoContext.Provider>
    </MediaEngineNavigation.Provider>
  );
}
