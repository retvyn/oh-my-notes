import type {
  BacklinkDto,
  BoardDto,
  CloudSyncRunDto,
  CloudSyncStatusDto,
  CoreSettingsDto,
  CoverDto,
  DatabaseDto,
  DiffLineDto,
  EntriesResult,
  EntryDto,
  ExportBundleDto,
  ImportBundleResultDto,
  ImportGuidesResult,
  LibraryInfoDto,
  LocalBackupDto,
  MermaidResultDto,
  NativeEnv,
  RestoreBackupResultDto,
  RichBlockDto,
  RichDocumentDto,
  SavedAssetDto,
  SearchHitDto,
  StudioPrefs,
  SyncOverviewDto,
  SyncRunResultDto,
  TestConnectionDto,
  TrashEntryDto,
  VersionDto,
} from './types';

interface Envelope<T> {
  ok: boolean;
  data?: T;
  error?: { code: string; message: string };
}

interface PendingCall {
  resolve: (value: unknown) => void;
  reject: (err: Error) => void;
}

declare global {
  interface Window {
    OmnNative?: {
      invoke: (callId: string, method: string, argsJson: string) => void;
    };
    __OMN_RESOLVE__?: (callId: string, payloadJson: string) => void;
    __OMN_ON_BACK__?: () => boolean;
    __OMN_FLUSH__?: () => void;
  }
}

let seq = 1;
const pending = new Map<string, PendingCall>();

if (typeof window !== 'undefined') {
  window.__OMN_RESOLVE__ = (callId: string, payloadJson: string) => {
    const entry = pending.get(callId);
    if (!entry) return;
    pending.delete(callId);
    try {
      const env = JSON.parse(payloadJson) as Envelope<unknown>;
      if (env.ok) {
        entry.resolve(env.data);
      } else {
        const msg = env.error ? `[${env.error.code}] ${env.error.message}` : 'Unknown bridge error';
        entry.reject(new Error(msg));
      }
    } catch (e) {
      entry.reject(e instanceof Error ? e : new Error(String(e)));
    }
  };
}

export function rpc<T>(method: string, args: Record<string, unknown> = {}): Promise<T> {
  if (!window.OmnNative) {
    return Promise.reject(new Error(`Native bridge unavailable for ${method}`));
  }
  const callId = `c_${seq++}`;
  return new Promise<T>((resolve, reject) => {
    pending.set(callId, {
      resolve: resolve as (v: unknown) => void,
      reject,
    });
    try {
      window.OmnNative!.invoke(callId, method, JSON.stringify(args));
    } catch (err) {
      pending.delete(callId);
      reject(err instanceof Error ? err : new Error(String(err)));
    }
  });
}

export const api = {
  getEnv: () => rpc<NativeEnv>('native.getEnv'),
  savePrefs: (prefs: StudioPrefs) => rpc<{ saved: boolean }>('native.savePrefs', { prefs }),
  setSystemBars: (lightIcons: boolean) => rpc<{ lightIcons: boolean }>('native.setSystemBars', { lightIcons }),
  haptic: (kind: 'light' | 'medium' | 'heavy' | 'confirm' | 'tick' = 'light') =>
    rpc<{ triggered: boolean }>('native.haptic', { kind }).catch(() => ({ triggered: false })),
  copyText: (text: string) => rpc<{ copied: boolean }>('native.copyText', { text }),
  readClipboard: () => rpc<{ text: string }>('native.readClipboard'),
  shareText: (title: string, text: string) => rpc<{ shared: boolean }>('native.shareText', { title, text }),
  shareFile: (path: string, title: string, mimeType = 'application/zip') =>
    rpc<{ shared: boolean }>('native.shareFile', { path, title, mimeType }),
  openExternalUrl: (url: string) => rpc<{ opened: boolean }>('native.openExternalUrl', { url }),
  importPresetCover: (name: string) => rpc<SavedAssetDto>('native.importPresetCover', { name }),
  pickImage: () => rpc<SavedAssetDto>('native.pickImage'),

  initLibrary: (libraryDir: string, appDataDir: string, deviceName: string, seedIfEmpty = true, chinese = false) =>
    rpc<{ libraryDir: string; seeded: boolean; entryCount: number }>('initLibrary', {
      libraryDir,
      appDataDir,
      deviceName,
      seedIfEmpty,
      chinese,
    }),

  listEntries: (opts: { folderId?: string | null; query?: string | null; filter?: string | null } = {}) =>
    rpc<EntriesResult>('listEntries', {
      folderId: opts.folderId ?? null,
      query: opts.query ?? null,
      filter: opts.filter ?? null,
    }),

  listTrash: () => rpc<TrashEntryDto[]>('listTrash'),
  loadRichDocument: (id: string) => rpc<RichDocumentDto>('loadRichDocument', { id }),
  saveRichDocument: (payload: {
    id: string;
    title: string;
    icon: string | null;
    cover: CoverDto | null;
    blocks: RichBlockDto[];
  }) => rpc<RichDocumentDto>('saveRichDocument', payload as unknown as Record<string, unknown>),
  saveDocumentMarkdown: (id: string, title: string, markdownBody: string) =>
    rpc<unknown>('saveDocument', { id, title, markdownBody }),
  updateDocumentMeta: (payload: {
    id: string;
    title?: string;
    icon?: string;
    clearIcon?: boolean;
    coverSrc?: string;
    coverX?: number;
    coverY?: number;
    clearCover?: boolean;
  }) => rpc<RichDocumentDto>('updateDocumentMeta', payload as unknown as Record<string, unknown>),

  createRichDocument: (opts: {
    title: string;
    parentId?: string | null;
    markdown?: boolean;
    initialMarkdown?: string | null;
    icon?: string | null;
    coverSrc?: string | null;
  }) => rpc<RichDocumentDto>('createRichDocument', opts as unknown as Record<string, unknown>),

  createFolder: (title: string, parentId?: string | null) =>
    rpc<EntryDto>('createFolder', { title, parentId: parentId ?? null }),
  renameEntry: (id: string, newTitle: string) => rpc<EntryDto>('renameEntry', { id, newTitle }),
  moveEntry: (id: string, parentId: string | null) => rpc<EntryDto>('moveEntry', { id, parentId }),
  setPinned: (id: string, pinned: boolean) => rpc<EntryDto>('setPinned', { id, pinned }),
  duplicateEntry: (id: string, newTitle?: string | null) =>
    rpc<EntryDto>('duplicateEntry', { id, newTitle: newTitle ?? null }),
  trashEntry: (id: string) => rpc<{ id: string; trashed: boolean }>('trashEntry', { id }),
  restoreTrash: (id: string) => rpc<{ id: string; restored: boolean; movedToRoot: boolean }>('restoreTrash', { id }),
  purgeTrash: (id: string) => rpc<{ id: string; purged: boolean }>('purgeTrash', { id }),
  emptyTrash: () => rpc<{ purgedCount: number }>('emptyTrash'),

  searchDocuments: (query: string) => rpc<SearchHitDto[]>('searchDocuments', { query }),
  getBacklinks: (id: string) => rpc<BacklinkDto[]>('getBacklinks', { id }),
  exportMarkdown: (id: string) => rpc<string>('exportMarkdown', { id }),

  listVersions: (id: string) => rpc<VersionDto[]>('listVersions', { id }),
  getVersionDiff: (id: string, name: string) => rpc<DiffLineDto[]>('getVersionDiff', { id, name }),
  restoreVersion: (id: string, name: string) => rpc<RichDocumentDto>('restoreVersion', { id, name }),
  saveVersionNow: (id: string, label?: string | null) =>
    rpc<VersionDto[]>('saveVersionNow', { id, label: label ?? null }),

  createBoard: (title: string, parentId?: string | null, initialSceneJson?: string | null) =>
    rpc<BoardDto>('createBoard', { title, parentId: parentId ?? null, initialSceneJson: initialSceneJson ?? null }),
  loadBoard: (id: string) => rpc<BoardDto>('loadBoard', { id }),
  saveBoard: (id: string, title: string, sceneJson: string) =>
    rpc<BoardDto>('saveBoard', { id, title, sceneJson }),

  createDatabase: (title: string, parentId?: string | null, template: 'blank' | 'demo' = 'blank') =>
    rpc<DatabaseDto>('createDatabase', { title, parentId: parentId ?? null, template }),
  loadDatabase: (id: string) => rpc<DatabaseDto>('loadDatabase', { id }),
  mutateDatabase: (id: string, mutation: Record<string, unknown>) =>
    rpc<DatabaseDto>('mutateDatabase', { id, mutation }),

  renderMermaid: (source: string, dark: boolean, width = 680) =>
    rpc<MermaidResultDto>('renderMermaid', { source, dark, width }),

  importGuides: (chinese: boolean) => rpc<ImportGuidesResult>('importGuides', { chinese }),
  getLibraryInfo: () => rpc<LibraryInfoDto>('getLibraryInfo'),

  getCoreSettings: () => rpc<CoreSettingsDto>('getCoreSettings'),
  updateCoreSettings: (patch: {
    deviceName?: string;
    localHistory?: boolean;
    historyRetentionDays?: number;
    trashDays?: number;
    syncProxy?: string;
  }) => rpc<CoreSettingsDto>('updateCoreSettings', patch),
  clearHistory: () => rpc<CoreSettingsDto>('clearHistory'),

  syncGetOverview: () => rpc<SyncOverviewDto>('syncGetOverview'),
  syncSaveProfile: (payload: Record<string, unknown>) => rpc<SyncOverviewDto>('syncSaveProfile', payload),
  syncToggleProfile: (id: string, enabled: boolean) =>
    rpc<SyncOverviewDto>('syncToggleProfile', { id, enabled }),
  syncDeleteProfile: (id: string) => rpc<SyncOverviewDto>('syncDeleteProfile', { id }),
  syncUpdateGlobalSettings: (patch: Record<string, unknown>) =>
    rpc<SyncOverviewDto>('syncUpdateGlobalSettings', patch),
  syncTestProfile: (id: string) => rpc<TestConnectionDto>('syncTestProfile', { id }),
  syncRunNow: (opts: { onlyBackends?: string[]; overrideProtect?: boolean } = {}) =>
    rpc<SyncRunResultDto>('syncRunNow', opts),
  syncExportBundle: (includeSecrets = true, passphrase?: string) =>
    rpc<ExportBundleDto>('syncExportBundle', { includeSecrets, passphrase: passphrase || null }),
  syncImportBundle: (payload: string, passphrase?: string) =>
    rpc<ImportBundleResultDto>('syncImportBundle', { payload, passphrase: passphrase || null }),

  cloudConnect: (pairingInput: string) => rpc<CloudSyncStatusDto>('cloudConnect', { pairingInput }),
  cloudUnlockE2ee: (password: string) => rpc<CloudSyncStatusDto>('cloudUnlockE2ee', { password }),
  cloudSyncNow: () => rpc<CloudSyncRunDto>('cloudSyncNow'),
  cloudSignOut: () => rpc<CloudSyncStatusDto>('cloudSignOut'),

  backupList: () => rpc<LocalBackupDto[]>('backupList'),
  backupCreate: () => rpc<LocalBackupDto>('backupCreate'),
  backupDelete: (fileName: string) => rpc<LocalBackupDto[]>('backupDelete', { fileName }),
  backupRestore: (fileName: string) => rpc<RestoreBackupResultDto>('backupRestore', { fileName }),
};
