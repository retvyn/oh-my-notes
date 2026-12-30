export type DocTheme = 'craft' | 'feishu' | 'notion' | 'obsidian';
export type CanvasTheme = 'meadow' | 'mist' | 'paper' | 'studio' | 'obsidian-dark' | 'nocturne';
export type PaperTint = 'default' | 'warm' | 'sepia' | 'sage' | 'slate';
export type FontPersonality = 'sans' | 'serif' | 'mono';
export type PageWidthMode = 'narrow' | 'standard' | 'wide' | 'full';
export type LineHeightMode = 'compact' | 'standard' | 'relaxed';
export type DefaultNewFormat = 'xml' | 'md';
export type LanguageMode = 'system' | 'zh' | 'en';
export type GalleryViewMode = 'gallery' | 'list';
export type FilterMode = 'folder' | 'pinned' | 'recent' | 'boards' | 'databases' | 'trash';

export interface StudioPrefs {
  docTheme: DocTheme;
  canvas: CanvasTheme;
  paperTint: PaperTint;
  font: FontPersonality;
  fontSize: number;
  lineHeight: LineHeightMode;
  pageWidth: PageWidthMode;
  language: LanguageMode;
  defaultNewFormat: DefaultNewFormat;
  galleryMode: GalleryViewMode;
  sidebarCollapsed: boolean;
  haptics: boolean;
  autoSave: boolean;
  codeWrap: boolean;
  codeLineNumbers: boolean;
  cjkSpacing: boolean;
  liveMermaid: boolean;
  showDocInfo: boolean;
  paragraphFocus: boolean;
  mdShortcuts: boolean;
  remoteImages: boolean;
}

export const DEFAULT_PREFS: StudioPrefs = {
  docTheme: 'craft',
  canvas: 'meadow',
  paperTint: 'default',
  font: 'sans',
  fontSize: 16,
  lineHeight: 'standard',
  pageWidth: 'standard',
  language: 'system',
  defaultNewFormat: 'xml',
  galleryMode: 'gallery',
  sidebarCollapsed: false,
  haptics: true,
  autoSave: true,
  codeWrap: false,
  codeLineNumbers: true,
  cjkSpacing: true,
  liveMermaid: true,
  showDocInfo: true,
  paragraphFocus: false,
  mdShortcuts: true,
  remoteImages: true,
};

export interface NativeEnv {
  platform: string;
  versionName: string;
  deviceName: string;
  sdkInt: number;
  locale: string;
  isDarkSystem: boolean;
  orientation?: 'landscape' | 'portrait';
  widthDp?: number;
  heightDp?: number;
  libraryDir: string;
  appDataDir: string;
  prefs: Partial<StudioPrefs> | null;
}

export interface CoreSettingsDto {
  deviceId: string;
  deviceName: string;
  localHistory: boolean;
  historyRetentionDays: number;
  historyFiles: number;
  historyBytes: number;
  trashDays: number;
  syncProxy: string;
}

export interface GlobalSyncSettingsDto {
  direction:
    | 'bidirectional'
    | 'incremental_push_only'
    | 'incremental_pull_only'
    | 'incremental_push_and_delete'
    | 'incremental_pull_and_delete';
  conflict:
    | 'smart_merge'
    | 'keep_both'
    | 'keep_newer'
    | 'keep_larger'
    | 'keep_local'
    | 'keep_remote';
  encryptionMode: 'none' | 'omn_e2ee';
  encryptFilenames: boolean;
  hasPassphrase: boolean;
  protectModifyPercentage: number;
  accurateMtime: boolean;
  syncUnderscoreItems: boolean;
  autoSyncMins: number;
  syncOnSave: boolean;
  syncOnSaveDelaySecs: number;
  showStatusBar: boolean;
  preferRemoteHistory: boolean;
  localHistoryKeepCount: number;
}

export interface S3ProfileViewDto {
  endpoint: string;
  bucket: string;
  region: string;
  prefix: string;
  pathStyle: boolean;
  hasAccessKey: boolean;
  hasSecretKey: boolean;
  accessKeyPreview: string;
}

export interface WebDavProfileViewDto {
  url: string;
  remotePath: string;
  username: string;
  hasPassword: boolean;
}

export interface OAuthProfileViewDto {
  accountEmail: string;
  remotePath: string;
}

export interface SyncSummaryDto {
  uploaded: number;
  downloaded: number;
  deletedLocal: number;
  deletedRemote: number;
  conflicts: number;
  unchanged: number;
}

export interface BackendStateDto {
  syncedFileCount: number;
  lastSuccessAt: number | null;
  lastError: string | null;
  lastErrorAt: number | null;
  lastSummary: SyncSummaryDto | null;
}

export interface SyncProfileDto {
  id: string;
  name: string;
  enabled: boolean;
  kind: 's3' | 'webdav' | 'google_drive' | 'one_drive' | 'dropbox';
  s3?: S3ProfileViewDto;
  webdav?: WebDavProfileViewDto;
  oauth?: OAuthProfileViewDto;
  state: BackendStateDto;
}

export interface CloudSyncStatusDto {
  connected: boolean;
  serverUrl: string;
  userName: string;
  userEmail: string;
  linkedLibraryId: string | null;
  e2eeEnabled: boolean;
  e2eeLocked: boolean;
  syncPaused: boolean;
  conflictsCount: number;
  knownServers: string[];
}

export interface SyncOverviewDto {
  settings: GlobalSyncSettingsDto;
  profiles: SyncProfileDto[];
  cloud: CloudSyncStatusDto;
}

export interface TestConnectionDto {
  ok: boolean;
  message: string;
}

export interface BackendRunItemDto {
  backendId: string;
  backendName: string;
  ok: boolean;
  uploaded: number;
  downloaded: number;
  deletedLocal: number;
  deletedRemote: number;
  merged: number;
  conflicts: number;
  unchanged: number;
  error: string | null;
}

export interface SyncRunResultDto {
  allOk: boolean;
  localMutated: boolean;
  passes: number;
  results: BackendRunItemDto[];
}

export interface ExportBundleDto {
  uri: string;
  json: string;
}

export interface ImportBundleResultDto {
  added: number;
  updated: number;
  preservedSecrets: number;
  updatedGlobalSettings: boolean;
  wasEncrypted: boolean;
}

export interface CloudSyncRunDto {
  uploaded: number;
  downloaded: number;
  merged: number;
  conflicts: number;
  localMutated: boolean;
  status: CloudSyncStatusDto;
}

export interface LocalBackupDto {
  fileName: string;
  path: string;
  archiveBytes: number;
  createdAt: number;
  fileCount: number;
  totalBytes: number;
  valid: boolean;
  error: string | null;
}

export interface RestoreBackupResultDto {
  totalFiles: number;
  configFilesRestored: number;
}

export interface BreadcrumbDto {
  id: string | null;
  title: string;
}

export interface EntryDto {
  id: string;
  title: string;
  icon: string | null;
  coverUrl: string | null;
  isFolder: boolean;
  kind: 'folder' | 'doc' | 'board' | 'table';
  markdown: boolean;
  readOnly: boolean;
  locked: boolean;
  pinned: boolean;
  parentId: string | null;
  rel: string;
  snippet: string;
  created: number;
  modified: number;
  tags: string[];
  childCount: number;
  wordCount: number;
}

export interface EntriesResult {
  entries: EntryDto[];
  breadcrumbs: BreadcrumbDto[];
}

export interface CoverDto {
  src: string;
  x: number;
  y: number;
  resolvedUrl?: string | null;
}

export interface RichInlineDto {
  kind: string;
  text?: string | null;
  targetId?: string | null;
  href?: string | null;
  color?: string | null;
  expire?: number | null;
  notify?: number | null;
  shouldNotify?: boolean | null;
  wholeDay?: boolean | null;
  rawXml?: string | null;
}

export interface RichMarksDto {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  code?: boolean;
  link?: string | null;
  textColor?: string | null;
  bgColor?: string | null;
  annotationKind?: string | null;
  annotationColor?: string | null;
  inline?: RichInlineDto | null;
  comments?: string[];
}

export interface RichRunDto {
  text: string;
  marks: RichMarksDto;
}

export interface RichTableCellDto {
  blocks: RichBlockDto[];
  bg?: string | null;
  colspan: number;
  rowspan: number;
  covered: boolean;
}

export interface RichTableDto {
  colWidths: number[];
  headerRows: number;
  headerCol: boolean;
  caption?: string | null;
  rows: RichTableCellDto[][];
}

export interface RichBlockDto {
  id: string;
  kind: string;
  runs: RichRunDto[];
  align?: string | null;
  bg?: string | null;
  folded: boolean;
  children: RichBlockDto[];
  level?: number | null;
  seq?: number | null;
  seqAuto?: boolean | null;
  done?: boolean | null;
  lang?: string | null;
  caption?: string | null;
  wrap?: boolean | null;
  lines?: boolean | null;
  emoji?: string | null;
  border?: string | null;
  textColor?: string | null;
  src?: string | null;
  srcKind?: string | null;
  resolvedUrl?: string | null;
  width?: number | null;
  height?: number | null;
  ratio?: number | null;
  table?: RichTableDto | null;
  fileName?: string | null;
  boardSvg?: string | null;
  boardSceneJson?: string | null;
  countdownDate?: string | null;
  countdownColor?: string | null;
  countdownDuration?: number | null;
  countdownStart?: number | null;
  rawTag?: string | null;
  rawXml?: string | null;
  comments?: string[];
}

export interface RichOutlineItemDto {
  blockId: string;
  level: number;
  text: string;
}

export interface BacklinkDto {
  id: string;
  title: string;
  icon: string | null;
  kind: string;
  snippet: string;
}

export interface RichDocumentDto {
  id: string;
  title: string;
  icon: string | null;
  cover: CoverDto | null;
  kind: string;
  markdown: boolean;
  readOnly: boolean;
  locked: boolean;
  pinned: boolean;
  parentId: string | null;
  rel: string;
  created: number;
  modified: number;
  props: string | null;
  tags: string[];
  blocks: RichBlockDto[];
  outline: RichOutlineItemDto[];
  backlinks: BacklinkDto[];
  markdownBody: string;
  wordCount: number;
  charCount: number;
}

export interface BoardDto {
  id: string;
  title: string;
  icon: string | null;
  pinned: boolean;
  locked: boolean;
  parentId: string | null;
  rel: string;
  modified: number;
  sceneJson: string;
  svg: string;
}

export interface DbSelectOptionDto {
  id: string;
  name: string;
  color: number;
}

export interface DbFieldDto {
  id: string;
  name: string;
  ty: string;
  computed: boolean;
  options: DbSelectOptionDto[];
  precision: number | null;
  currency: string;
  maxStars: number;
  prefix: string;
}

export interface DbViewDto {
  id: string;
  name: string;
  kind: 'grid' | 'kanban' | 'calendar' | 'gantt' | 'form' | string;
  stackFieldId: string | null;
  hiddenFieldIds: string[];
  fieldOrder: string[];
}

export interface DbCellDto {
  kind: string;
  display: string;
  text?: string;
  number?: number;
  boolVal?: boolean;
  dateMs?: number;
  selectIds?: string[];
  linkIds?: string[];
}

export interface DbRecordDto {
  id: string;
  auto: number;
  created: number;
  modified: number;
  cells: Record<string, DbCellDto>;
  body: string | null;
}

export interface DbTableDto {
  id: string;
  name: string;
  fields: DbFieldDto[];
  views: DbViewDto[];
  records: DbRecordDto[];
}

export interface DatabaseDto {
  id: string;
  title: string;
  icon: string | null;
  pinned: boolean;
  locked: boolean;
  parentId: string | null;
  rel: string;
  modified: number;
  tables: DbTableDto[];
}

export interface VersionDto {
  name: string;
  ms: number;
  size: number;
  label: string | null;
}

export interface DiffLineDto {
  kind: 'same' | 'added' | 'removed';
  text: string;
}

export interface TrashEntryDto {
  id: string;
  title: string;
  isFolder: boolean;
  kind: string;
  deleted: number;
  parentId: string | null;
}

export interface SearchHitDto {
  id: string;
  title: string;
  icon: string | null;
  isFolder: boolean;
  kind: string;
  rel: string;
  snippet: string;
  matchCount: number;
}

export interface LibraryInfoDto {
  libraryDir: string;
  noteCount: number;
  boardCount: number;
  databaseCount: number;
  folderCount: number;
  trashCount: number;
  totalBytes: number;
}

export interface MermaidResultDto {
  svg: string;
  width: number;
  height: number;
}

export interface SavedAssetDto {
  relPath: string;
  url: string;
}

export interface ImportGuidesResult {
  folderId: string;
  folderName: string;
  entryCount: number;
}
