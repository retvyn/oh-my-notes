import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api } from './bridge';
import { DatabaseStudio } from './components/DatabaseStudio';
import { InspectorPanel } from './components/InspectorPanel';
import { RichEditor } from './components/RichEditor';
import { EntryActionsSheet, ModalShell, PromptModal, SearchModal } from './components/StudioModals';
import { SettingsAtelier, type SettingsTabId } from './components/SettingsAtelier';
import { WhiteboardStudio } from './components/WhiteboardStudio';
import { getDict, resolveLang } from './i18n';
import {
  IconBack,
  IconBoard,
  IconChevronRight,
  IconClock,
  IconClose,
  IconCloud,
  IconDatabase,
  IconDoc,
  IconFolioFolder,
  IconFolder,
  IconGrid,
  IconInspector,
  IconList,
  IconMore,
  IconPalette,
  IconPin,
  IconPlus,
  IconRestore,
  IconSearch,
  IconSettings,
  IconSidebar,
  IconTrash,
} from './icons';
import type {
  BoardDto,
  BreadcrumbDto,
  DatabaseDto,
  EntryDto,
  FilterMode,
  LibraryInfoDto,
  NativeEnv,
  RichDocumentDto,
  SearchHitDto,
  StudioPrefs,
  SyncOverviewDto,
  TrashEntryDto,
} from './types';
import { DEFAULT_PREFS } from './types';

type ActiveSurface =
  | { kind: 'gallery' }
  | { kind: 'doc'; doc: RichDocumentDto }
  | { kind: 'board'; board: BoardDto }
  | { kind: 'db'; db: DatabaseDto };

function formatShortDate(sec: number): string {
  if (!sec) return '';
  const d = new Date(sec < 1e12 ? sec * 1000 : sec);
  return `${d.getMonth() + 1}/${d.getDate()}`;
}

export const App: React.FC = () => {
  const [env, setEnv] = useState<NativeEnv | null>(null);
  const [prefs, setPrefs] = useState<StudioPrefs>(DEFAULT_PREFS);
  const [ready, setReady] = useState(false);
  const [initError, setInitError] = useState<string | null>(null);
  const [bootSeq, setBootSeq] = useState(0);
  const [docSyncNonce, setDocSyncNonce] = useState(0);

  const [filterMode, setFilterMode] = useState<FilterMode>('folder');
  const [folderId, setFolderId] = useState<string | null>(null);
  const [entries, setEntries] = useState<EntryDto[]>([]);
  const [rootEntries, setRootEntries] = useState<EntryDto[]>([]);
  const [breadcrumbs, setBreadcrumbs] = useState<BreadcrumbDto[]>([]);
  const [trashItems, setTrashItems] = useState<TrashEntryDto[]>([]);
  const [libraryInfo, setLibraryInfo] = useState<LibraryInfoDto | null>(null);

  const [surface, setSurface] = useState<ActiveSurface>({ kind: 'gallery' });
  const [saveStatus, setSaveStatus] = useState<'saved' | 'saving' | 'unsaved'>('saved');

  const [drawerOpen, setDrawerOpen] = useState(false);
  const [inspectorOpen, setInspectorOpen] = useState(false);
  const [showSearch, setShowSearch] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTabId>('sync');
  const [syncOverview, setSyncOverview] = useState<SyncOverviewDto | null>(null);
  const [showCreateSheet, setShowCreateSheet] = useState(false);
  const [actionEntry, setActionEntry] = useState<EntryDto | null>(null);
  const [promptState, setPromptState] = useState<{
    title: string;
    initial: string;
    onConfirm: (v: string) => void;
  } | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [viewport, setViewport] = useState<{
    width: number;
    height: number;
    orientation: 'landscape' | 'portrait';
  }>(() => {
    const w = typeof window !== 'undefined' ? window.innerWidth : 1024;
    const h = typeof window !== 'undefined' ? window.innerHeight : 640;
    return { width: w, height: h, orientation: w >= h ? 'landscape' : 'portrait' };
  });

  const isNarrow = viewport.width < 900;

  useEffect(() => {
    const syncViewport = () => {
      const w = window.innerWidth;
      const h = window.innerHeight;
      setViewport({ width: w, height: h, orientation: w >= h ? 'landscape' : 'portrait' });
    };
    const onNativeConfig = (ev: Event) => {
      const detail = (ev as CustomEvent<{ orientation?: 'landscape' | 'portrait' }>).detail;
      const w = window.innerWidth;
      const h = window.innerHeight;
      const orient = detail?.orientation || (w >= h ? 'landscape' : 'portrait');
      setViewport({ width: w, height: h, orientation: orient });
    };
    window.addEventListener('resize', syncViewport);
    window.addEventListener('orientationchange', syncViewport);
    window.addEventListener('omn-config', onNativeConfig);
    return () => {
      window.removeEventListener('resize', syncViewport);
      window.removeEventListener('orientationchange', syncViewport);
      window.removeEventListener('omn-config', onNativeConfig);
    };
  }, []);

  const flushRef = useRef<() => Promise<void> | void>(() => {});
  const cancelPendingRef = useRef<() => void>(() => {});
  const openSeqRef = useRef(0);
  const refreshSeqRef = useRef(0);
  const toastTimerRef = useRef<number | null>(null);
  const skipInitialRefreshRef = useRef(true);
  const bgSyncBusyRef = useRef(false);
  const pendingBgSyncRef = useRef(false);
  const lastBgSyncAtRef = useRef(0);
  const saveSyncTimerRef = useRef<number | null>(null);
  const prevSaveStatusRef = useRef<'saved' | 'saving' | 'unsaved'>('saved');
  const surfaceRef = useRef<ActiveSurface>(surface);
  const saveStatusRef = useRef<'saved' | 'saving' | 'unsaved'>(saveStatus);
  const syncOverviewRef = useRef<SyncOverviewDto | null>(syncOverview);
  const refreshLibraryRef = useRef<() => Promise<void>>(async () => {});
  surfaceRef.current = surface;
  saveStatusRef.current = saveStatus;
  syncOverviewRef.current = syncOverview;

  const isDark = prefs.canvas === 'obsidian-dark' || prefs.canvas === 'nocturne';
  const lang = resolveLang(prefs.language, env?.locale || navigator.language || 'en');
  const dict = useMemo(() => getDict(lang), [lang]);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
    if (toastTimerRef.current) window.clearTimeout(toastTimerRef.current);
    toastTimerRef.current = window.setTimeout(() => setToast(null), 2400);
  }, []);

  const requestPrompt = useCallback(
    (title: string, initial: string, onConfirm: (val: string) => void) => {
      setPromptState({ title, initial, onConfirm });
    },
    []
  );

  // Sync theme, typography & responsive orientation attributes to document root
  useEffect(() => {
    const root = document.documentElement;
    root.setAttribute('data-canvas', prefs.canvas);
    root.setAttribute('data-doc-theme', prefs.docTheme);
    root.setAttribute('data-paper-tint', prefs.paperTint || 'default');
    root.setAttribute('data-font', prefs.font);
    root.setAttribute('data-code-wrap', String(Boolean(prefs.codeWrap)));
    root.setAttribute('data-paragraph-focus', String(Boolean(prefs.paragraphFocus)));
    root.setAttribute('data-orientation', viewport.orientation);
    const layoutTier =
      viewport.width >= 900
        ? 'tablet-landscape'
        : viewport.orientation === 'landscape' && viewport.height < 520
        ? 'phone-landscape'
        : viewport.width >= 600
        ? 'tablet-portrait'
        : 'phone-portrait';
    root.setAttribute('data-layout', layoutTier);
    root.style.setProperty('--doc-font-size', `${prefs.fontSize}px`);
    const lh =
      prefs.lineHeight === 'compact' ? '1.5' : prefs.lineHeight === 'relaxed' ? '1.85' : '1.65';
    root.style.setProperty('--doc-line-height', lh);
    const maxW =
      prefs.pageWidth === 'narrow'
        ? '640px'
        : prefs.pageWidth === 'wide'
        ? '980px'
        : prefs.pageWidth === 'full'
        ? '100%'
        : '780px';
    root.style.setProperty('--doc-max-width', maxW);
    if (window.OmnNative) {
      void api.setSystemBars(isDark);
    }
  }, [
    prefs.canvas,
    prefs.docTheme,
    prefs.paperTint,
    prefs.font,
    prefs.fontSize,
    prefs.lineHeight,
    prefs.pageWidth,
    prefs.codeWrap,
    prefs.paragraphFocus,
    viewport.width,
    viewport.height,
    viewport.orientation,
    isDark,
  ]);

  const updatePrefs = useCallback((patch: Partial<StudioPrefs>) => {
    setPrefs((prev) => {
      const next = { ...prev, ...patch };
      if (window.OmnNative) {
        void api.savePrefs(next);
      }
      return next;
    });
  }, []);

  const refreshLibrary = useCallback(
    async (nextFilter = filterMode, nextFolder = folderId) => {
      const seq = ++refreshSeqRef.current;
      try {
        if (nextFilter === 'trash') {
          const [info, rootRes, t] = await Promise.all([
            api.getLibraryInfo(),
            api.listEntries({ folderId: null, filter: 'folder' }),
            api.listTrash(),
          ]);
          if (seq !== refreshSeqRef.current) return;
          setLibraryInfo(info);
          setRootEntries(rootRes.entries);
          setTrashItems(t);
          setEntries([]);
          setBreadcrumbs([{ id: null, title: dict.trash }]);
        } else if (nextFilter === 'folder' && nextFolder === null) {
          const [info, rootRes] = await Promise.all([
            api.getLibraryInfo(),
            api.listEntries({ folderId: null, filter: 'folder' }),
          ]);
          if (seq !== refreshSeqRef.current) return;
          setLibraryInfo(info);
          setRootEntries(rootRes.entries);
          setEntries(rootRes.entries);
          setBreadcrumbs(rootRes.breadcrumbs);
        } else {
          const [info, rootRes, res] = await Promise.all([
            api.getLibraryInfo(),
            api.listEntries({ folderId: null, filter: 'folder' }),
            api.listEntries({
              folderId: nextFilter === 'folder' ? nextFolder : null,
              filter: nextFilter,
            }),
          ]);
          if (seq !== refreshSeqRef.current) return;
          setLibraryInfo(info);
          setRootEntries(rootRes.entries);
          setEntries(res.entries);
          setBreadcrumbs(res.breadcrumbs);
        }
      } catch (e) {
        if (seq !== refreshSeqRef.current) return;
        showToast(e instanceof Error ? e.message : String(e));
      }
    },
    [filterMode, folderId, dict.trash, showToast]
  );

  // Boot sequence
  useEffect(() => {
    let alive = true;
    setInitError(null);
    async function boot() {
      try {
        const nativeEnv = await api.getEnv();
        if (!alive) return;
        setEnv(nativeEnv);
        const rawPrefs = nativeEnv.prefs || {};
        const mergedPrefs: StudioPrefs = {
          ...DEFAULT_PREFS,
          ...rawPrefs,
          canvas:
            (rawPrefs.canvas as string | undefined) === 'midnight'
              ? 'nocturne'
              : rawPrefs.canvas || (nativeEnv.isDarkSystem ? 'nocturne' : DEFAULT_PREFS.canvas),
        };
        setPrefs(mergedPrefs);

        const seedChinese = nativeEnv.locale.toLowerCase().startsWith('zh');
        await api.initLibrary(
          nativeEnv.libraryDir,
          nativeEnv.appDataDir,
          nativeEnv.deviceName,
          true,
          seedChinese
        );
        if (!alive) return;
        const [info, rootRes, syncOv] = await Promise.all([
          api.getLibraryInfo(),
          api.listEntries({ folderId: null, filter: 'folder' }),
          api.syncGetOverview().catch(() => null),
        ]);
        if (!alive) return;
        setLibraryInfo(info);
        setRootEntries(rootRes.entries);
        setEntries(rootRes.entries);
        setBreadcrumbs(rootRes.breadcrumbs);
        if (syncOv) setSyncOverview(syncOv);
        setReady(true);
      } catch (e) {
        if (!alive) return;
        setInitError(e instanceof Error ? e.message : String(e));
      }
    }
    void boot();
    return () => {
      alive = false;
    };
  }, [bootSeq]);

  useEffect(() => {
    if (!ready) return;
    if (skipInitialRefreshRef.current) {
      skipInitialRefreshRef.current = false;
      return;
    }
    void refreshLibrary(filterMode, folderId);
  }, [ready, filterMode, folderId]);

  refreshLibraryRef.current = () => refreshLibrary();

  const reloadActiveSurfaceIfClean = useCallback(async () => {
    if (saveStatusRef.current !== 'saved') return;
    const cur = surfaceRef.current;
    if (cur.kind === 'gallery') return;
    try {
      if (cur.kind === 'doc') {
        const fresh = await api.loadRichDocument(cur.doc.id);
        setSurface((prev) =>
          prev.kind === 'doc' && prev.doc.id === fresh.id ? { kind: 'doc', doc: fresh } : prev
        );
        setDocSyncNonce((n) => n + 1);
      } else if (cur.kind === 'board') {
        const fresh = await api.loadBoard(cur.board.id);
        setSurface((prev) =>
          prev.kind === 'board' && prev.board.id === fresh.id ? { kind: 'board', board: fresh } : prev
        );
      } else if (cur.kind === 'db') {
        const fresh = await api.loadDatabase(cur.db.id);
        setSurface((prev) =>
          prev.kind === 'db' && prev.db.id === fresh.id ? { kind: 'db', db: fresh } : prev
        );
      }
    } catch {
    }
  }, []);

  const runBackgroundSync = useCallback(async () => {
    if (!ready) return;
    if (bgSyncBusyRef.current) {
      pendingBgSyncRef.current = true;
      return;
    }
    if (typeof document !== 'undefined' && document.hidden) return;
    const ov = syncOverviewRef.current;
    if (!ov) return;
    const hasStorage = ov.profiles.some((p) => p.enabled);
    const hasCloud = Boolean(ov.cloud.connected && !ov.cloud.e2eeLocked);
    if (!hasStorage && !hasCloud) return;

    bgSyncBusyRef.current = true;
    pendingBgSyncRef.current = false;
    lastBgSyncAtRef.current = Date.now();
    let mutated = false;
    try {
      if (hasStorage) {
        try {
          const res = await api.syncRunNow();
          mutated = mutated || res.localMutated;
        } catch {
        }
      }
      if (hasCloud) {
        try {
          const cr = await api.cloudSyncNow();
          mutated = mutated || cr.localMutated;
        } catch {
        }
      }
    } finally {
      bgSyncBusyRef.current = false;
      try {
        const freshOv = await api.syncGetOverview();
        setSyncOverview(freshOv);
      } catch {
      }
      if (mutated) {
        void refreshLibraryRef.current();
        void reloadActiveSurfaceIfClean();
      }
      if (pendingBgSyncRef.current) {
        pendingBgSyncRef.current = false;
        const delayMs = Math.max(1, syncOverviewRef.current?.settings.syncOnSaveDelaySecs || 5) * 1000;
        if (saveSyncTimerRef.current !== null) {
          window.clearTimeout(saveSyncTimerRef.current);
        }
        saveSyncTimerRef.current = window.setTimeout(() => {
          saveSyncTimerRef.current = null;
          void runBackgroundSync();
        }, delayMs);
      }
    }
  }, [ready, reloadActiveSurfaceIfClean]);

  const scheduleSaveSync = useCallback(() => {
    const ov = syncOverviewRef.current;
    if (!ready || !ov?.settings.syncOnSave) return;
    const hasStorage = ov.profiles.some((p) => p.enabled);
    const hasCloud = Boolean(ov.cloud.connected && !ov.cloud.e2eeLocked);
    if (!hasStorage && !hasCloud) return;
    if (bgSyncBusyRef.current) {
      pendingBgSyncRef.current = true;
      return;
    }
    if (saveSyncTimerRef.current !== null) {
      window.clearTimeout(saveSyncTimerRef.current);
    }
    const delayMs = Math.max(1, ov.settings.syncOnSaveDelaySecs || 5) * 1000;
    saveSyncTimerRef.current = window.setTimeout(() => {
      saveSyncTimerRef.current = null;
      void runBackgroundSync();
    }, delayMs);
  }, [ready, runBackgroundSync]);

  useEffect(() => {
    const prev = prevSaveStatusRef.current;
    prevSaveStatusRef.current = saveStatus;
    if (prev === 'saving' && saveStatus === 'saved') {
      scheduleSaveSync();
    }
  }, [saveStatus, scheduleSaveSync]);

  useEffect(() => {
    return () => {
      if (saveSyncTimerRef.current !== null) {
        window.clearTimeout(saveSyncTimerRef.current);
        saveSyncTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!ready) return;
    const mins = syncOverview?.settings.autoSyncMins ?? 0;
    if (mins <= 0) return;
    const intervalMs = mins * 60_000;
    const timer = window.setInterval(() => {
      void runBackgroundSync();
    }, intervalMs);
    const onVisibility = () => {
      if (!document.hidden && Date.now() - lastBgSyncAtRef.current >= intervalMs) {
        void runBackgroundSync();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [ready, syncOverview?.settings.autoSyncMins, runBackgroundSync]);

  // Register Android back & flush hooks
  useEffect(() => {
    window.__OMN_FLUSH__ = () => {
      flushRef.current();
    };
    window.__OMN_ON_BACK__ = () => {
      if (promptState) {
        setPromptState(null);
        return true;
      }
      if (actionEntry) {
        setActionEntry(null);
        return true;
      }
      if (showCreateSheet) {
        setShowCreateSheet(false);
        return true;
      }
      if (showSearch) {
        setShowSearch(false);
        return true;
      }
      if (showSettings) {
        setShowSettings(false);
        return true;
      }
      if (drawerOpen) {
        setDrawerOpen(false);
        return true;
      }
      if (inspectorOpen) {
        setInspectorOpen(false);
        return true;
      }
      if (surface.kind !== 'gallery') {
        ++openSeqRef.current;
        const flushed = flushRef.current();
        setSurface({ kind: 'gallery' });
        void refreshLibrary();
        if (flushed && typeof (flushed as Promise<void>).finally === 'function') {
          void (flushed as Promise<void>).finally(() => {
            void refreshLibrary();
          });
        }
        return true;
      }
      if (folderId) {
        const parentCrumb = breadcrumbs.length >= 2 ? breadcrumbs[breadcrumbs.length - 2] : null;
        setFolderId(parentCrumb?.id ?? null);
        return true;
      }
      if (filterMode !== 'folder') {
        setFilterMode('folder');
        return true;
      }
      return false;
    };
  }, [
    promptState,
    actionEntry,
    showCreateSheet,
    showSearch,
    showSettings,
    drawerOpen,
    inspectorOpen,
    surface.kind,
    folderId,
    breadcrumbs,
    filterMode,
    refreshLibrary,
  ]);

  const openEntry = useCallback(
    async (entry: { id: string; isFolder?: boolean; kind: string }) => {
      const seq = ++openSeqRef.current;
      void flushRef.current();
      setDrawerOpen(false);
      if (entry.isFolder || entry.kind === 'folder') {
        setFilterMode('folder');
        setFolderId(entry.id);
        setSurface({ kind: 'gallery' });
        return;
      }
      try {
        if (entry.kind === 'board') {
          const board = await api.loadBoard(entry.id);
          if (seq !== openSeqRef.current) return;
          setSurface({ kind: 'board', board });
          setInspectorOpen(false);
        } else if (entry.kind === 'table') {
          const db = await api.loadDatabase(entry.id);
          if (seq !== openSeqRef.current) return;
          setSurface({ kind: 'db', db });
          setInspectorOpen(false);
        } else {
          const doc = await api.loadRichDocument(entry.id);
          if (seq !== openSeqRef.current) return;
          setSurface({ kind: 'doc', doc });
        }
        if (prefs.haptics) void api.haptic('light');
      } catch (e) {
        if (seq !== openSeqRef.current) return;
        showToast(e instanceof Error ? e.message : String(e));
      }
    },
    [prefs.haptics, showToast]
  );

  const handleCreateNote = async (isMarkdown: boolean) => {
    setShowCreateSheet(false);
    const seq = ++openSeqRef.current;
    void flushRef.current();
    try {
      const created = await api.createRichDocument({
        title: dict.untitled,
        parentId: filterMode === 'folder' ? folderId : null,
        markdown: isMarkdown,
        icon: isMarkdown ? '📝' : '✦',
        coverSrc: isMarkdown ? null : 'preset:gradient-2',
      });
      if (seq !== openSeqRef.current) return;
      setSurface({ kind: 'doc', doc: created });
      void refreshLibrary();
      if (prefs.haptics) void api.haptic('confirm');
    } catch (e) {
      if (seq !== openSeqRef.current) return;
      showToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleCreateBoard = async () => {
    setShowCreateSheet(false);
    const seq = ++openSeqRef.current;
    void flushRef.current();
    try {
      const created = await api.createBoard(
        dict.newBoard,
        filterMode === 'folder' ? folderId : null
      );
      if (seq !== openSeqRef.current) return;
      setSurface({ kind: 'board', board: created });
      setInspectorOpen(false);
      void refreshLibrary();
      if (prefs.haptics) void api.haptic('confirm');
    } catch (e) {
      if (seq !== openSeqRef.current) return;
      showToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleCreateDatabase = async (template: 'blank' | 'demo') => {
    setShowCreateSheet(false);
    const seq = ++openSeqRef.current;
    void flushRef.current();
    try {
      const created = await api.createDatabase(
        template === 'demo' ? dict.newDatabaseDemo : dict.newDatabase,
        filterMode === 'folder' ? folderId : null,
        template
      );
      if (seq !== openSeqRef.current) return;
      setSurface({ kind: 'db', db: created });
      setInspectorOpen(false);
      void refreshLibrary();
      if (prefs.haptics) void api.haptic('confirm');
    } catch (e) {
      if (seq !== openSeqRef.current) return;
      showToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleCreateFolder = () => {
    setShowCreateSheet(false);
    requestPrompt(dict.folderPrompt, '', async (name) => {
      const clean = name.trim();
      if (!clean) return;
      try {
        await api.createFolder(clean, filterMode === 'folder' ? folderId : null);
        void refreshLibrary();
      } catch (e) {
        showToast(e instanceof Error ? e.message : String(e));
      }
    });
  };

  const handleBackToGallery = () => {
    ++openSeqRef.current;
    const flushed = flushRef.current();
    setSurface({ kind: 'gallery' });
    setInspectorOpen(false);
    void refreshLibrary();
    if (flushed && typeof (flushed as Promise<void>).finally === 'function') {
      void (flushed as Promise<void>).finally(() => {
        void refreshLibrary();
      });
    }
  };

  const handleToggleCurrentPin = async () => {
    if (surface.kind === 'gallery') return;
    const id =
      surface.kind === 'doc' ? surface.doc.id : surface.kind === 'board' ? surface.board.id : surface.db.id;
    const pinned =
      surface.kind === 'doc'
        ? surface.doc.pinned
        : surface.kind === 'board'
        ? surface.board.pinned
        : surface.db.pinned;
    try {
      await api.setPinned(id, !pinned);
      if (surface.kind === 'doc') setSurface({ kind: 'doc', doc: { ...surface.doc, pinned: !pinned } });
      if (surface.kind === 'board') setSurface({ kind: 'board', board: { ...surface.board, pinned: !pinned } });
      if (surface.kind === 'db') setSurface({ kind: 'db', db: { ...surface.db, pinned: !pinned } });
      void refreshLibrary();
    } catch (e) {
      showToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleTrashCurrent = async () => {
    if (surface.kind === 'gallery') return;
    const id =
      surface.kind === 'doc' ? surface.doc.id : surface.kind === 'board' ? surface.board.id : surface.db.id;
    cancelPendingRef.current();
    ++openSeqRef.current;
    try {
      await api.trashEntry(id);
      setSurface({ kind: 'gallery' });
      setInspectorOpen(false);
      void refreshLibrary();
    } catch (e) {
      showToast(e instanceof Error ? e.message : String(e));
    }
  };

  if (initError) {
    return (
      <div className="studio-root" style={{ alignItems: 'center', justifyContent: 'center', padding: 24 }}>
        <div className="empty-atelier">
          <img src="/branding/app-icon-352.webp" alt="Oh My Notes" style={{ width: 72, height: 72, borderRadius: 18 }} />
          <h3>{dict.initErrorTitle}</h3>
          <p>{initError}</p>
          <button
            type="button"
            className="pill-btn primary"
            onClick={() => setBootSeq((n) => n + 1)}
          >
            {dict.retry}
          </button>
        </div>
      </div>
    );
  }

  if (!ready) {
    return (
      <div className="studio-root" style={{ alignItems: 'center', justifyContent: 'center' }}>
        <div className="studio-meadow-bg" />
        <div className="studio-meadow-scrim" />
        <div style={{ position: 'relative', zIndex: 5, textAlign: 'center' }}>
          <img
            src="/branding/app-icon-352.webp"
            alt="Oh My Notes"
            style={{ width: 68, height: 68, borderRadius: 18, boxShadow: 'var(--shadow-float)' }}
          />
          <div style={{ marginTop: 12, fontSize: 15, fontWeight: 650, color: 'var(--ink-primary)' }}>
            Oh My Notes
          </div>
        </div>
      </div>
    );
  }

  const activeId =
    surface.kind === 'doc' ? surface.doc.id : surface.kind === 'board' ? surface.board.id : surface.kind === 'db' ? surface.db.id : null;

  const activeTitle =
    surface.kind === 'doc'
      ? surface.doc.title
      : surface.kind === 'board'
      ? surface.board.title
      : surface.kind === 'db'
      ? surface.db.title
      : breadcrumbs[breadcrumbs.length - 1]?.title || dict.library;

  const activePinned =
    surface.kind === 'doc'
      ? surface.doc.pinned
      : surface.kind === 'board'
      ? surface.board.pinned
      : surface.kind === 'db'
      ? surface.db.pinned
      : false;

  const navItems: { id: FilterMode; label: string; icon: React.ReactNode; count?: number }[] = [
    { id: 'folder', label: dict.allNotes, icon: <IconFolder size={17} />, count: (libraryInfo?.noteCount || 0) + (libraryInfo?.boardCount || 0) + (libraryInfo?.databaseCount || 0) },
    { id: 'pinned', label: dict.pinned, icon: <IconPin size={17} /> },
    { id: 'recent', label: dict.recent, icon: <IconClock size={17} /> },
    { id: 'boards', label: dict.boards, icon: <IconBoard size={17} />, count: libraryInfo?.boardCount },
    { id: 'databases', label: dict.databases, icon: <IconDatabase size={17} />, count: libraryInfo?.databaseCount },
    { id: 'trash', label: dict.trash, icon: <IconTrash size={17} />, count: libraryInfo?.trashCount },
  ];

  return (
    <div className="studio-root">
      <div className="studio-meadow-bg" />
      <div className="studio-meadow-scrim" />

      {drawerOpen && <div className="rail-backdrop" onClick={() => setDrawerOpen(false)} />}

      {/* LEFT ATELIER RAIL */}
      <nav
        className={`studio-rail ${prefs.sidebarCollapsed ? 'collapsed' : ''} ${drawerOpen ? 'drawer-open' : ''}`}
        aria-label="Library navigation"
      >
        <div className="rail-brand">
          <img src="/branding/app-icon-352.webp" alt="Oh My Notes" className="rail-brand-icon" />
          <div className="rail-brand-meta">
            <div className="rail-brand-title">{dict.appName}</div>
          </div>
          {drawerOpen && (
            <button type="button" className="icon-btn" style={{ width: 32, height: 32 }} onClick={() => setDrawerOpen(false)}>
              <IconClose size={16} />
            </button>
          )}
        </div>

        <button
          type="button"
          className="rail-search-btn"
          onClick={() => {
            setDrawerOpen(false);
            setShowSearch(true);
          }}
        >
          <IconSearch size={15} />
          <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
            {dict.searchPlaceholder}
          </span>
        </button>

        <div className="rail-nav-group">
          {navItems.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`rail-item ${surface.kind === 'gallery' && filterMode === item.id ? 'active' : ''}`}
              onClick={() => {
                ++openSeqRef.current;
                const flushed = flushRef.current();
                setFilterMode(item.id);
                if (item.id === 'folder') setFolderId(null);
                setSurface({ kind: 'gallery' });
                setDrawerOpen(false);
                if (flushed && typeof (flushed as Promise<void>).finally === 'function') {
                  void (flushed as Promise<void>).finally(() => {
                    void refreshLibrary(item.id, item.id === 'folder' ? null : folderId);
                  });
                }
              }}
            >
              {item.icon}
              <span>{item.label}</span>
              {item.count !== undefined && item.count > 0 && (
                <span className="rail-item-count">{item.count}</span>
              )}
            </button>
          ))}
        </div>

        <div className="rail-section-label">{dict.library}</div>
        <div className="rail-scroll">
          {rootEntries.map((entry) => (
            <button
              key={entry.id}
              type="button"
              className={`rail-doc-row ${activeId === entry.id || (surface.kind === 'gallery' && folderId === entry.id) ? 'active' : ''}`}
              onClick={() => void openEntry(entry)}
            >
              <span className="rail-doc-emoji">
                {entry.icon ? (
                  entry.icon
                ) : entry.isFolder ? (
                  <IconFolder size={15} />
                ) : entry.kind === 'board' ? (
                  <IconBoard size={15} />
                ) : entry.kind === 'table' ? (
                  <IconDatabase size={15} />
                ) : (
                  <IconDoc size={15} />
                )}
              </span>
              <span className="rail-doc-title">{entry.title}</span>
              {entry.pinned && <IconPin size={12} />}
            </button>
          ))}
        </div>

        <div className="rail-footer">
          <button
            type="button"
            className="pill-btn primary"
            style={{ flex: 1, height: 38 }}
            onClick={() => {
              setDrawerOpen(false);
              setShowCreateSheet(true);
            }}
          >
            <IconPlus size={16} /> {dict.create}
          </button>
          <button
            type="button"
            className="icon-btn sync-rail-btn"
            aria-label={dict.settingsSync}
            onClick={() => {
              setDrawerOpen(false);
              setSettingsTab('sync');
              setShowSettings(true);
            }}
          >
            <IconCloud size={18} />
            {((syncOverview?.profiles.some((p) => p.enabled) ?? false) ||
              (syncOverview?.cloud.connected ?? false)) && <span className="sync-rail-dot" />}
          </button>
          <button
            type="button"
            className="icon-btn"
            aria-label={dict.settings}
            onClick={() => {
              setDrawerOpen(false);
              setSettingsTab('general');
              setShowSettings(true);
            }}
          >
            <IconSettings size={18} />
          </button>
        </div>
      </nav>

      {/* MAIN STUDIO WORKSPACE */}
      <div className="studio-main">
        <header className="studio-topbar topbar-glass">
          <button
            type="button"
            className="icon-btn"
            aria-label="Toggle sidebar"
            onClick={() => {
              if (window.innerWidth < 900) {
                setDrawerOpen((v) => !v);
              } else {
                updatePrefs({ sidebarCollapsed: !prefs.sidebarCollapsed });
              }
            }}
          >
            <IconSidebar size={18} />
          </button>

          {surface.kind !== 'gallery' ? (
            <>
              <button type="button" className="pill-btn subtle" style={{ height: 34 }} onClick={handleBackToGallery} aria-label={dict.backToLibrary}>
                <IconBack size={15} /> <span className="topbar-back-label">{dict.backToLibrary}</span>
              </button>
              <div
                style={{
                  flex: 1,
                  minWidth: 0,
                  fontWeight: 650,
                  fontSize: 15,
                  whiteSpace: 'nowrap',
                  overflow: 'hidden',
                  textOverflow: 'ellipsis',
                  paddingLeft: 4,
                }}
              >
                {activeTitle}
              </div>
              <span className="save-badge">
                <span className={`save-dot ${saveStatus === 'saved' ? '' : 'saving'}`} />
                <span className="save-badge-text">
                  {saveStatus === 'saving' ? dict.saving : saveStatus === 'unsaved' ? dict.unsaved : dict.saved}
                </span>
              </span>
              <button
                type="button"
                className={`icon-btn ${activePinned ? 'active' : ''}`}
                aria-label={activePinned ? dict.unpin : dict.pin}
                onClick={() => void handleToggleCurrentPin()}
              >
                <IconPin size={17} />
              </button>
              {surface.kind === 'doc' && (
                <button
                  type="button"
                  className={`icon-btn ${inspectorOpen ? 'active' : ''}`}
                  aria-label="Inspector"
                  onClick={() => setInspectorOpen((v) => !v)}
                >
                  <IconInspector size={18} />
                </button>
              )}
            </>
          ) : (
            <>
              <div className="breadcrumbs">
                {breadcrumbs.map((crumb, idx) => {
                  const isLast = idx === breadcrumbs.length - 1;
                  return (
                    <React.Fragment key={crumb.id || 'root'}>
                      {idx > 0 && <IconChevronRight size={14} />}
                      <button
                        type="button"
                        className={`crumb-btn ${isLast ? 'current' : ''}`}
                        onClick={() => {
                          setFilterMode('folder');
                          setFolderId(crumb.id);
                        }}
                      >
                        {crumb.id === null && filterMode === 'folder' ? dict.library : crumb.title}
                      </button>
                    </React.Fragment>
                  );
                })}
              </div>
              <button type="button" className="icon-btn" aria-label="Search" onClick={() => setShowSearch(true)}>
                <IconSearch size={18} />
              </button>
              <button type="button" className="icon-btn" aria-label={dict.style} onClick={() => setInspectorOpen((v) => !v)}>
                <IconPalette size={18} />
              </button>
              <button
                type="button"
                className="icon-btn"
                aria-label={dict.settings}
                onClick={() => {
                  setSettingsTab('general');
                  setShowSettings(true);
                }}
              >
                <IconSettings size={18} />
              </button>
            </>
          )}
        </header>

        <div className="workspace-split">
          {surface.kind === 'gallery' && (
            <div className="workspace-scroll">
              <div className="atelier-wrap">
                {filterMode !== 'trash' ? (
                  <>
                    {/* EDITORIAL HERO ATELIER HEADER */}
                    <section className="atelier-hero">
                      <div className="atelier-hero-top">
                        <div style={{ display: 'flex', alignItems: 'center', gap: 14 }}>
                          {(isNarrow || prefs.sidebarCollapsed) && !folderId && (
                            <img
                              src="/branding/app-icon-352.webp"
                              alt="Oh My Notes"
                              style={{ width: 46, height: 46, borderRadius: 13, boxShadow: '0 3px 12px rgba(0,0,0,0.12)', flexShrink: 0 }}
                            />
                          )}
                          <div>
                            <h1 className="atelier-hero-title">
                              {folderId
                                ? breadcrumbs[breadcrumbs.length - 1]?.title || dict.library
                                : filterMode === 'pinned'
                                ? dict.pinned
                                : filterMode === 'recent'
                                ? dict.recent
                                : filterMode === 'boards'
                                ? dict.boards
                                : filterMode === 'databases'
                                ? dict.databases
                                : dict.appName}
                            </h1>
                          </div>
                        </div>

                        {libraryInfo && (
                          <div className="atelier-stats-strip">
                            <span className="atelier-stat">
                              <strong>{libraryInfo.noteCount}</strong> {dict.notesCount}
                            </span>
                            <span className="atelier-stat">
                              <strong>{libraryInfo.boardCount}</strong> {dict.boardsCount}
                            </span>
                            <span className="atelier-stat">
                              <strong>{libraryInfo.databaseCount}</strong> {dict.databasesCount}
                            </span>
                            <span className="atelier-stat">
                              <strong>{libraryInfo.folderCount}</strong> {dict.foldersCount}
                            </span>
                          </div>
                        )}
                      </div>

                      <div className="atelier-actions-row">
                        <button type="button" className="pill-btn primary" onClick={() => void handleCreateNote(false)}>
                          <IconPlus size={15} /> {dict.newNote}
                        </button>
                        <button type="button" className="pill-btn" onClick={() => void handleCreateNote(true)}>
                          <IconDoc size={15} /> {dict.newMarkdown}
                        </button>
                        <button type="button" className="pill-btn" onClick={() => void handleCreateBoard()}>
                          <IconBoard size={15} /> {dict.newBoard}
                        </button>
                        <button type="button" className="pill-btn" onClick={() => void handleCreateDatabase('demo')}>
                          <IconDatabase size={15} /> {dict.newDatabase}
                        </button>
                        <button type="button" className="pill-btn subtle" onClick={handleCreateFolder}>
                          <IconFolder size={15} /> {dict.newFolder}
                        </button>
                      </div>
                    </section>

                    <div className="atelier-toolbar">
                      <div className="filter-tabs">
                        {(
                          [
                            ['folder', dict.allNotes],
                            ['pinned', dict.pinned],
                            ['recent', dict.recent],
                            ['boards', dict.boards],
                            ['databases', dict.databases],
                          ] as [FilterMode, string][]
                        ).map(([mode, label]) => (
                          <button
                            key={mode}
                            type="button"
                            className={`pill-btn ${filterMode === mode ? 'primary' : 'subtle'}`}
                            style={{ height: 32, fontSize: 13 }}
                            onClick={() => {
                              setFilterMode(mode);
                              if (mode === 'folder') setFolderId(null);
                            }}
                          >
                            {label}
                          </button>
                        ))}
                      </div>

                      <div className="view-seg">
                        <button
                          type="button"
                          className={`view-seg-btn ${prefs.galleryMode === 'gallery' ? 'active' : ''}`}
                          onClick={() => updatePrefs({ galleryMode: 'gallery' })}
                        >
                          <IconGrid size={14} /> {dict.galleryView}
                        </button>
                        <button
                          type="button"
                          className={`view-seg-btn ${prefs.galleryMode === 'list' ? 'active' : ''}`}
                          onClick={() => updatePrefs({ galleryMode: 'list' })}
                        >
                          <IconList size={14} /> {dict.listView}
                        </button>
                      </div>
                    </div>

                    {entries.length === 0 ? (
                      <div className="empty-atelier">
                        <img src="/illus/empty-list.svg" alt="" />
                        <h3>{dict.emptyFolderTitle}</h3>
                        <button type="button" className="pill-btn primary" onClick={() => void handleCreateNote(false)}>
                          <IconPlus size={15} /> {dict.newNote}
                        </button>
                      </div>
                    ) : prefs.galleryMode === 'gallery' ? (
                      <div className="gallery-grid">
                        {entries.map((entry, idx) => (
                          <div
                            key={entry.id}
                            className="folio-card"
                            style={{ animationDelay: `${Math.min(idx, 10) * 28}ms`, cursor: 'pointer' }}
                            onClick={() => void openEntry(entry)}
                          >
                            {entry.isFolder ? (
                              <div className="folio-folder-banner">
                                <span className="folio-kind-chip">
                                  <IconFolder size={12} /> {entry.childCount} {dict.itemsUnit}
                                </span>
                                <div style={{ display: 'flex', alignItems: 'center' }}>
                                  <IconFolioFolder />
                                </div>
                              </div>
                            ) : entry.coverUrl ? (
                              <div className="folio-cover">
                                <img src={entry.coverUrl} alt="" loading="lazy" />
                                <span className="folio-kind-chip">
                                  {entry.markdown ? dict.badgeMd : dict.badgeDoc}
                                </span>
                              </div>
                            ) : entry.kind === 'board' ? (
                              <div className="folio-specimen folio-specimen-board">
                                <span className="folio-kind-chip">
                                  <IconBoard size={12} /> {dict.badgeBoard}
                                </span>
                                <div style={{ display: 'flex', alignItems: 'center', gap: 8, opacity: 0.85 }}>
                                  <div style={{ width: 48, height: 30, borderRadius: 7, border: '1.8px solid var(--accent)', background: 'var(--accent-soft)' }} />
                                  <span style={{ color: 'var(--accent)', fontWeight: 700 }}>→</span>
                                  <div style={{ width: 34, height: 34, borderRadius: '50%', border: '1.8px solid var(--ink-secondary)', background: 'var(--bg-surface-alt)' }} />
                                </div>
                              </div>
                            ) : entry.kind === 'table' ? (
                              <div className="folio-specimen folio-specimen-db">
                                <span className="folio-kind-chip">
                                  <IconDatabase size={12} /> {dict.badgeTable}
                                </span>
                                <div className="mini-db-grid">
                                  <div className="mini-db-cell head" />
                                  <div className="mini-db-cell head" />
                                  <div className="mini-db-cell head" />
                                  <div className="mini-db-cell" />
                                  <div className="mini-db-cell" />
                                  <div className="mini-db-cell" />
                                  <div className="mini-db-cell" />
                                  <div className="mini-db-cell" />
                                  <div className="mini-db-cell" />
                                </div>
                              </div>
                            ) : (
                              <div className="folio-specimen">
                                <span className="folio-kind-chip">
                                  {entry.markdown ? dict.badgeMd : dict.badgeDoc}
                                </span>
                                <div className="folio-specimen-excerpt">
                                  {entry.snippet || dict.untitled}
                                </div>
                              </div>
                            )}

                            <div className="folio-body">
                              <div className="folio-title-row">
                                <div className="folio-title">
                                  {entry.icon && !entry.isFolder ? `${entry.icon} ` : ''}
                                  {entry.title}
                                </div>
                                <button
                                  type="button"
                                  className="icon-btn"
                                  style={{ width: 28, height: 28, marginTop: -3, marginRight: -6 }}
                                  aria-label="Actions"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    setActionEntry(entry);
                                  }}
                                >
                                  <IconMore size={16} />
                                </button>
                              </div>

                              <div className="folio-meta">
                                <span>
                                  {entry.isFolder
                                    ? `${entry.childCount} ${dict.itemsUnit}`
                                    : entry.wordCount > 0
                                    ? `${entry.wordCount} ${dict.wordsUnit}`
                                    : entry.kind === 'board'
                                    ? dict.badgeBoard
                                    : entry.kind === 'table'
                                    ? dict.badgeTable
                                    : dict.badgeDoc}
                                </span>
                                <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                                  {entry.pinned && (
                                    <span className="folio-pin-dot">
                                      <IconPin size={12} />
                                    </span>
                                  )}
                                  {formatShortDate(entry.modified)}
                                </span>
                              </div>
                            </div>
                          </div>
                        ))}
                      </div>
                    ) : (
                      <div className="list-stack">
                        {entries.map((entry) => (
                          <div
                            key={entry.id}
                            className="list-row"
                            style={{ cursor: 'pointer' }}
                            onClick={() => void openEntry(entry)}
                          >
                            <div className="list-row-icon">
                              {entry.coverUrl ? (
                                <img src={entry.coverUrl} alt="" />
                              ) : entry.icon ? (
                                <span>{entry.icon}</span>
                              ) : entry.isFolder ? (
                                <IconFolder size={18} />
                              ) : entry.kind === 'board' ? (
                                <IconBoard size={18} />
                              ) : entry.kind === 'table' ? (
                                <IconDatabase size={18} />
                              ) : (
                                <IconDoc size={18} />
                              )}
                            </div>
                            <div className="list-row-body">
                              <div className="list-row-title">{entry.title}</div>
                              <div className="list-row-sub">
                                {entry.snippet ||
                                  (entry.isFolder
                                    ? `${entry.childCount} ${dict.itemsUnit}`
                                    : entry.rel)}
                              </div>
                            </div>
                            <span style={{ fontSize: 12, color: 'var(--ink-muted)', flexShrink: 0 }}>
                              {formatShortDate(entry.modified)}
                            </span>
                            <button
                              type="button"
                              className="icon-btn"
                              style={{ width: 32, height: 32 }}
                              onClick={(e) => {
                                e.stopPropagation();
                                setActionEntry(entry);
                              }}
                            >
                              <IconMore size={16} />
                            </button>
                          </div>
                        ))}
                      </div>
                    )}
                  </>
                ) : (
                  /* TRASH VIEW */
                  <div>
                    <div className="atelier-toolbar">
                      <h2 style={{ margin: 0, fontSize: 22, fontWeight: 750 }}>{dict.trash}</h2>
                      {trashItems.length > 0 && (
                        <button
                          type="button"
                          className="pill-btn danger"
                          onClick={async () => {
                            try {
                              await api.emptyTrash();
                              void refreshLibrary('trash', null);
                            } catch (e) {
                              showToast(e instanceof Error ? e.message : String(e));
                            }
                          }}
                        >
                          <IconTrash size={14} /> {dict.emptyTrash}
                        </button>
                      )}
                    </div>
                    {trashItems.length === 0 ? (
                      <div className="empty-atelier">
                        <img src="/illus/empty-trash.svg" alt="" />
                        <h3>{dict.trashEmpty}</h3>
                      </div>
                    ) : (
                      <div className="list-stack">
                        {trashItems.map((t) => (
                          <div key={t.id} className="list-row">
                            <div className="list-row-icon">
                              {t.isFolder ? <IconFolder size={18} /> : <IconDoc size={18} />}
                            </div>
                            <div className="list-row-body">
                              <div className="list-row-title">{t.title}</div>
                              <div className="list-row-sub">{t.kind}</div>
                            </div>
                            <button
                              type="button"
                              className="pill-btn subtle"
                              style={{ height: 32, fontSize: 12.5 }}
                              onClick={async () => {
                                try {
                                  await api.restoreTrash(t.id);
                                  void refreshLibrary('trash', null);
                                } catch (e) {
                                  showToast(e instanceof Error ? e.message : String(e));
                                }
                              }}
                            >
                              <IconRestore size={14} /> {dict.restore}
                            </button>
                            <button
                              type="button"
                              className="pill-btn danger"
                              style={{ height: 32, fontSize: 12.5 }}
                              onClick={async () => {
                                try {
                                  await api.purgeTrash(t.id);
                                  void refreshLibrary('trash', null);
                                } catch (e) {
                                  showToast(e instanceof Error ? e.message : String(e));
                                }
                              }}
                            >
                              {dict.purge}
                            </button>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>
          )}

          {surface.kind === 'doc' && (
            <RichEditor
              doc={surface.doc}
              docSyncNonce={docSyncNonce}
              dict={dict}
              isDark={isDark}
              haptics={prefs.haptics}
              autoSave={prefs.autoSave}
              railCollapsed={prefs.sidebarCollapsed || isNarrow}
              inspectorOpen={inspectorOpen}
              onDocUpdated={(next) =>
                setSurface((prev) =>
                  prev.kind === 'doc' && prev.doc.id === next.id ? { kind: 'doc', doc: next } : prev
                )
              }
              onOpenDoc={(id) => void openEntry({ id, kind: 'doc' })}
              onSaveStatus={setSaveStatus}
              onToast={showToast}
              onRequestPrompt={requestPrompt}
              registerFlush={(fn) => {
                flushRef.current = fn;
              }}
              registerCancelPending={(fn) => {
                cancelPendingRef.current = fn;
              }}
            />
          )}

          {surface.kind === 'board' && (
            <WhiteboardStudio
              board={surface.board}
              dict={dict}
              isDark={isDark}
              haptics={prefs.haptics}
              onSaveStatus={setSaveStatus}
              onBoardUpdated={(next) =>
                setSurface((prev) =>
                  prev.kind === 'board' && prev.board.id === next.id
                    ? { kind: 'board', board: next }
                    : prev
                )
              }
              onToast={showToast}
              onRequestPrompt={requestPrompt}
              registerFlush={(fn) => {
                flushRef.current = fn;
              }}
              registerCancelPending={(fn) => {
                cancelPendingRef.current = fn;
              }}
            />
          )}

          {surface.kind === 'db' && (
            <DatabaseStudio
              db={surface.db}
              dict={dict}
              isDark={isDark}
              haptics={prefs.haptics}
              onDbUpdated={(next) => {
                setSurface((prev) =>
                  prev.kind === 'db' && prev.db.id === next.id ? { kind: 'db', db: next } : prev
                );
                scheduleSaveSync();
              }}
              onToast={showToast}
            />
          )}

          {inspectorOpen && (
            <InspectorPanel
              doc={surface.kind === 'doc' ? surface.doc : null}
              dict={dict}
              prefs={prefs}
              onUpdatePrefs={updatePrefs}
              onClose={() => setInspectorOpen(false)}
              onOpenDoc={(id) => void openEntry({ id, kind: 'doc' })}
              onDocRestored={(next) => {
                cancelPendingRef.current();
                setSurface((prev) =>
                  prev.kind === 'doc' && prev.doc.id === next.id ? { kind: 'doc', doc: next } : prev
                );
                setDocSyncNonce((n) => n + 1);
                scheduleSaveSync();
              }}
              onTogglePin={() => void handleToggleCurrentPin()}
              onTrashCurrent={() => void handleTrashCurrent()}
              onFlushBeforeExport={() => flushRef.current()}
              onToast={showToast}
            />
          )}
        </div>
      </div>

      {/* CREATE NEW ITEM SHEET */}
      {showCreateSheet && (
        <ModalShell variant="sheet" title={dict.create} onClose={() => setShowCreateSheet(false)}>
          <div className="tile-grid">
            <button type="button" className="tile-btn" onClick={() => void handleCreateNote(false)}>
              <IconDoc size={18} /> {dict.newNote}
            </button>
            <button type="button" className="tile-btn" onClick={() => void handleCreateNote(true)}>
              <IconDoc size={18} /> {dict.newMarkdown}
            </button>
            <button type="button" className="tile-btn" onClick={() => void handleCreateBoard()}>
              <IconBoard size={18} /> {dict.newBoard}
            </button>
            <button type="button" className="tile-btn" onClick={() => void handleCreateDatabase('blank')}>
              <IconDatabase size={18} /> {dict.newDatabase}
            </button>
            <button type="button" className="tile-btn" onClick={() => void handleCreateDatabase('demo')}>
              <IconDatabase size={18} /> {dict.newDatabaseDemo}
            </button>
            <button type="button" className="tile-btn" onClick={handleCreateFolder}>
              <IconFolder size={18} /> {dict.newFolder}
            </button>
          </div>
        </ModalShell>
      )}

      {showSearch && (
        <SearchModal
          dict={dict}
          onClose={() => setShowSearch(false)}
          onSelectHit={(hit: SearchHitDto) => void openEntry(hit)}
        />
      )}

      {showSettings && (
        <SettingsAtelier
          dict={dict}
          prefs={prefs}
          env={env}
          libraryInfo={libraryInfo}
          initialTab={settingsTab}
          onUpdatePrefs={updatePrefs}
          onRefreshLibrary={() => {
            void refreshLibrary();
            void reloadActiveSurfaceIfClean();
          }}
          onBackupRestored={() => {
            cancelPendingRef.current();
            ++openSeqRef.current;
            setSurface({ kind: 'gallery' });
            setInspectorOpen(false);
            setFolderId(null);
            setFilterMode('folder');
            void refreshLibrary('folder', null);
          }}
          onSyncOverviewChange={setSyncOverview}
          onClose={() => setShowSettings(false)}
          onToast={showToast}
        />
      )}

      {actionEntry && (
        <EntryActionsSheet
          entry={actionEntry}
          dict={dict}
          onClose={() => setActionEntry(null)}
          onPin={async () => {
            try {
              await api.setPinned(actionEntry.id, !actionEntry.pinned);
              void refreshLibrary();
            } catch (e) {
              showToast(e instanceof Error ? e.message : String(e));
            }
          }}
          onRename={() => {
            const target = actionEntry;
            requestPrompt(dict.renamePrompt, target.title, async (newTitle) => {
              const clean = newTitle.trim();
              if (!clean) return;
              try {
                await api.renameEntry(target.id, clean);
                void refreshLibrary();
              } catch (e) {
                showToast(e instanceof Error ? e.message : String(e));
              }
            });
          }}
          onDuplicate={async () => {
            try {
              await api.duplicateEntry(actionEntry.id);
              void refreshLibrary();
            } catch (e) {
              showToast(e instanceof Error ? e.message : String(e));
            }
          }}
          onTrash={async () => {
            try {
              await api.trashEntry(actionEntry.id);
              void refreshLibrary();
            } catch (e) {
              showToast(e instanceof Error ? e.message : String(e));
            }
          }}
        />
      )}

      {promptState && (
        <PromptModal
          title={promptState.title}
          initialValue={promptState.initial}
          dict={dict}
          onCancel={() => setPromptState(null)}
          onConfirm={(v) => {
            const cb = promptState.onConfirm;
            setPromptState(null);
            cb(v);
          }}
        />
      )}

      {toast && <div className="studio-toast">{toast}</div>}
    </div>
  );
};
