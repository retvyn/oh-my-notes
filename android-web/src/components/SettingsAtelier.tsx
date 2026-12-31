import React, { useCallback, useEffect, useState } from 'react';
import { api } from '../bridge';
import type { Dict } from '../i18n';
import {
  IconCheck,
  IconClose,
  IconCloud,
  IconCopy,
  IconDownload,
  IconEdit,
  IconGlobe,
  IconHardDrive,
  IconHistory,
  IconPalette,
  IconPlus,
  IconRestore,
  IconServer,
  IconShare,
  IconShield,
  IconSliders,
  IconSync,
  IconTrash,
  IconUpload,
} from '../icons';
import type {
  CoreSettingsDto,
  DefaultNewFormat,
  LanguageMode,
  LibraryInfoDto,
  LocalBackupDto,
  NativeEnv,
  StudioPrefs,
  SyncOverviewDto,
  SyncProfileDto,
  SyncRunResultDto,
} from '../types';
import { AppearanceControls } from './AppearanceControls';
import { SegmentedControl } from './SegmentedControl';
import { prefersReducedMotion } from '../motion/physics';
import { useBackHandler } from '../motion/backStack';

export type SettingsTabId =
  | 'sync'
  | 'general'
  | 'appearance'
  | 'editing'
  | 'history'
  | 'network';

export interface SettingsAtelierProps {
  dict: Dict;
  prefs: StudioPrefs;
  env: NativeEnv | null;
  libraryInfo: LibraryInfoDto | null;
  initialTab?: SettingsTabId;
  onUpdatePrefs: (patch: Partial<StudioPrefs>) => void;
  onRefreshLibrary: () => void;
  onBackupRestored?: () => void;
  onSyncOverviewChange?: (ov: SyncOverviewDto) => void;
  onClose: () => void;
  onToast: (msg: string) => void;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function formatTime(secOrMs: number | null | undefined): string {
  if (!secOrMs) return '';
  const ms = secOrMs < 1e12 ? secOrMs * 1000 : secOrMs;
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

interface ProfileFormState {
  id: string | null;
  kind: 'webdav' | 's3';
  name: string;
  enabled: boolean;
  url: string;
  remotePath: string;
  username: string;
  password: string;
  endpoint: string;
  bucket: string;
  region: string;
  prefix: string;
  accessKey: string;
  secretKey: string;
  pathStyle: boolean;
}

const EMPTY_WEBDAV: ProfileFormState = {
  id: null,
  kind: 'webdav',
  name: 'WebDAV',
  enabled: true,
  url: '',
  remotePath: 'OhMyNotes',
  username: '',
  password: '',
  endpoint: '',
  bucket: '',
  region: '',
  prefix: '',
  accessKey: '',
  secretKey: '',
  pathStyle: false,
};

const EMPTY_S3: ProfileFormState = {
  id: null,
  kind: 's3',
  name: 'S3',
  enabled: true,
  url: '',
  remotePath: '',
  username: '',
  password: '',
  endpoint: '',
  bucket: '',
  region: 'auto',
  prefix: 'oh-my-notes',
  accessKey: '',
  secretKey: '',
  pathStyle: true,
};

export const SettingsAtelier: React.FC<SettingsAtelierProps> = ({
  dict,
  prefs,
  env,
  libraryInfo,
  initialTab = 'sync',
  onUpdatePrefs,
  onRefreshLibrary,
  onBackupRestored,
  onSyncOverviewChange,
  onClose,
  onToast,
}) => {
  const [tab, setTab] = useState<SettingsTabId>(initialTab);
  const [coreSettings, setCoreSettings] = useState<CoreSettingsDto | null>(null);
  const [syncOverview, setSyncOverview] = useState<SyncOverviewDto | null>(null);
  const [backups, setBackups] = useState<LocalBackupDto[]>([]);

  const [deviceNameInput, setDeviceNameInput] = useState('');
  const [proxyInput, setProxyInput] = useState('');

  const [profileForm, setProfileForm] = useState<ProfileFormState | null>(null);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [testResults, setTestResults] = useState<Record<string, { ok: boolean; message: string }>>({});
  const [syncing, setSyncing] = useState(false);
  const [lastRun, setLastRun] = useState<SyncRunResultDto | null>(null);

  const [passphraseInput, setPassphraseInput] = useState('');
  const [bundleImportText, setBundleImportText] = useState('');
  const [bundleImportPass, setBundleImportPass] = useState('');
  const [bundleExportPass, setBundleExportPass] = useState('');
  const [exportedUri, setExportedUri] = useState<string | null>(null);

  const [pairingInput, setPairingInput] = useState('');
  const [cloudE2eePass, setCloudE2eePass] = useState('');
  const [cloudBusy, setCloudBusy] = useState(false);

  const [backupBusy, setBackupBusy] = useState(false);
  const [stage, setStage] = useState<'entering' | 'entered' | 'exiting'>('entering');
  const closingRef = React.useRef(false);
  const closeTimerRef = React.useRef<number | null>(null);
  const mountedRef = React.useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    let raf2 = 0;
    const raf1 = window.requestAnimationFrame(() => {
      raf2 = window.requestAnimationFrame(() => setStage('entered'));
    });
    return () => {
      mountedRef.current = false;
      window.cancelAnimationFrame(raf1);
      if (raf2) window.cancelAnimationFrame(raf2);
      if (closeTimerRef.current !== null) window.clearTimeout(closeTimerRef.current);
    };
  }, []);

  const requestClose = useCallback(() => {
    if (closingRef.current) return;
    closingRef.current = true;
    setStage('exiting');
    const dur = prefersReducedMotion() ? 110 : 170;
    closeTimerRef.current = window.setTimeout(() => onClose(), dur);
  }, [onClose]);

  useBackHandler(true, requestClose);

  const loadAll = useCallback(async () => {
    try {
      const [core, syncOv, bkList] = await Promise.all([
        api.getCoreSettings(),
        api.syncGetOverview(),
        api.backupList(),
      ]);
      if (!mountedRef.current) return;
      setCoreSettings(core);
      setDeviceNameInput(core.deviceName);
      setProxyInput(core.syncProxy);
      setSyncOverview(syncOv);
      onSyncOverviewChange?.(syncOv);
      setBackups(bkList);
    } catch (e) {
      if (mountedRef.current) onToast(e instanceof Error ? e.message : String(e));
    }
  }, [onSyncOverviewChange, onToast]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  const applySyncOverview = useCallback(
    (ov: SyncOverviewDto) => {
      setSyncOverview(ov);
      onSyncOverviewChange?.(ov);
    },
    [onSyncOverviewChange]
  );

  const handleSaveProfile = async () => {
    if (!profileForm) return;
    try {
      const ov = await api.syncSaveProfile({
        id: profileForm.id,
        name: profileForm.name,
        enabled: profileForm.enabled,
        kind: profileForm.kind,
        url: profileForm.url,
        remotePath: profileForm.remotePath,
        username: profileForm.username,
        password: profileForm.password,
        endpoint: profileForm.endpoint,
        bucket: profileForm.bucket,
        region: profileForm.region,
        prefix: profileForm.prefix,
        accessKey: profileForm.accessKey,
        secretKey: profileForm.secretKey,
        pathStyle: profileForm.pathStyle,
      });
      applySyncOverview(ov);
      setProfileForm(null);
      onToast(dict.saved);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleEditProfile = (p: SyncProfileDto) => {
    if (p.kind === 'webdav' && p.webdav) {
      setProfileForm({
        ...EMPTY_WEBDAV,
        id: p.id,
        name: p.name,
        enabled: p.enabled,
        url: p.webdav.url,
        remotePath: p.webdav.remotePath,
        username: p.webdav.username,
        password: '',
      });
    } else if (p.kind === 's3' && p.s3) {
      setProfileForm({
        ...EMPTY_S3,
        id: p.id,
        name: p.name,
        enabled: p.enabled,
        endpoint: p.s3.endpoint,
        bucket: p.s3.bucket,
        region: p.s3.region,
        prefix: p.s3.prefix,
        pathStyle: p.s3.pathStyle,
        accessKey: '',
        secretKey: '',
      });
    }
  };

  const handleTestProfile = async (id: string) => {
    setTestingId(id);
    try {
      const res = await api.syncTestProfile(id);
      setTestResults((prev) => ({ ...prev, [id]: res }));
      onToast(res.ok ? `✓ ${res.message}` : res.message);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setTestResults((prev) => ({ ...prev, [id]: { ok: false, message: msg } }));
      onToast(msg);
    } finally {
      setTestingId(null);
    }
  };

  const handleSyncAllNow = async () => {
    if (syncing) return;
    setSyncing(true);
    let mutated = false;
    try {
      const enabledCount = syncOverview?.profiles.filter((p) => p.enabled).length ?? 0;
      if (enabledCount > 0) {
        const res = await api.syncRunNow();
        setLastRun(res);
        mutated = mutated || res.localMutated;
      }
      if (syncOverview?.cloud.connected && !syncOverview.cloud.e2eeLocked) {
        const cr = await api.cloudSyncNow();
        mutated = mutated || cr.localMutated;
        onToast(`↑${cr.uploaded} ↓${cr.downloaded} ⇄${cr.merged}`);
      }
      if (enabledCount === 0 && !syncOverview?.cloud.connected) {
        onToast(dict.syncNotConfigured);
      }
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    } finally {
      try {
        const freshOv = await api.syncGetOverview();
        applySyncOverview(freshOv);
      } catch {
      }
      if (mutated) {
        onRefreshLibrary();
      }
      setSyncing(false);
    }
  };

  const handleGlobalSyncPatch = async (patch: Record<string, unknown>): Promise<boolean> => {
    try {
      const ov = await api.syncUpdateGlobalSettings(patch);
      applySyncOverview(ov);
      return true;
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
      return false;
    }
  };

  const handleImportBundle = async () => {
    if (!bundleImportText.trim()) return;
    try {
      const rep = await api.syncImportBundle(bundleImportText.trim(), bundleImportPass.trim() || undefined);
      setBundleImportText('');
      setBundleImportPass('');
      const ov = await api.syncGetOverview();
      applySyncOverview(ov);
      onToast(`+${rep.added} / ↻${rep.updated}`);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleExportBundle = async () => {
    try {
      const out = await api.syncExportBundle(true, bundleExportPass.trim() || undefined);
      setExportedUri(out.uri);
      await api.copyText(out.uri);
      onToast(dict.copiedToast);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleCloudConnect = async () => {
    if (!pairingInput.trim()) return;
    setCloudBusy(true);
    try {
      await api.cloudConnect(pairingInput.trim());
      setPairingInput('');
      const ov = await api.syncGetOverview();
      applySyncOverview(ov);
      onToast(dict.syncReady);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    } finally {
      setCloudBusy(false);
    }
  };

  const handleCloudUnlock = async () => {
    if (!cloudE2eePass.trim()) return;
    setCloudBusy(true);
    try {
      await api.cloudUnlockE2ee(cloudE2eePass.trim());
      setCloudE2eePass('');
      const ov = await api.syncGetOverview();
      applySyncOverview(ov);
      onToast(dict.saved);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    } finally {
      setCloudBusy(false);
    }
  };

  const handleCloudSignOut = async () => {
    setCloudBusy(true);
    try {
      await api.cloudSignOut();
      const ov = await api.syncGetOverview();
      applySyncOverview(ov);
      onToast(dict.syncCloudDisconnect);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    } finally {
      setCloudBusy(false);
    }
  };

  const handleCorePatch = async (patch: {
    deviceName?: string;
    localHistory?: boolean;
    historyRetentionDays?: number;
    trashDays?: number;
    syncProxy?: string;
  }) => {
    try {
      const next = await api.updateCoreSettings(patch);
      setCoreSettings(next);
      onToast(dict.saved);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleCreateBackup = async () => {
    if (backupBusy) return;
    setBackupBusy(true);
    try {
      await api.backupCreate();
      const list = await api.backupList();
      setBackups(list);
      onToast(dict.backupCreated);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    } finally {
      setBackupBusy(false);
    }
  };

  const enabledBackendsCount = syncOverview?.profiles.filter((p) => p.enabled).length ?? 0;
  const totalSyncChannels = enabledBackendsCount + (syncOverview?.cloud.connected ? 1 : 0);

  const navTabs: { id: SettingsTabId; label: string; icon: React.ReactNode; badge?: string }[] = [
    {
      id: 'sync',
      label: dict.settingsSync,
      icon: <IconCloud size={17} />,
      badge: totalSyncChannels > 0 ? String(totalSyncChannels) : undefined,
    },
    { id: 'general', label: dict.settingsGeneral, icon: <IconSliders size={17} /> },
    { id: 'appearance', label: dict.settingsAppearance, icon: <IconPalette size={17} /> },
    { id: 'editing', label: dict.settingsEditing, icon: <IconEdit size={17} /> },
    { id: 'history', label: dict.settingsHistory, icon: <IconHistory size={17} /> },
    { id: 'network', label: dict.settingsNetwork, icon: <IconGlobe size={17} /> },
  ];

  const ToggleRow: React.FC<{
    title: string;
    desc?: string;
    checked: boolean;
    onToggle: () => void;
    borderTop?: boolean;
  }> = ({ title, desc, checked, onToggle, borderTop }) => (
    <div
      className="settings-row"
      style={borderTop ? { paddingTop: 11, borderTop: '1px solid var(--line-subtle)' } : undefined}
    >
      <div style={{ flex: 1, minWidth: 0, paddingRight: 10 }}>
        <div style={{ fontWeight: 580, fontSize: 14, color: 'var(--ink-primary)' }}>{title}</div>
        {desc && (
          <div style={{ fontSize: 12, color: 'var(--ink-secondary)', marginTop: 2, lineHeight: 1.4 }}>
            {desc}
          </div>
        )}
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        className={`toggle-switch ${checked ? 'on' : ''}`}
        onClick={onToggle}
      >
        <span className="toggle-knob" />
      </button>
    </div>
  );

  return (
    <div className="modal-host">
      <div className={`modal-backdrop stage-${stage}`} onClick={requestClose} aria-hidden="true" />
      <div
        role="dialog"
        aria-modal="true"
        className={`settings-atelier stage-${stage}`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-head settings-atelier-head">
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <img src="/branding/app-icon-352.webp" alt="Oh My Notes" style={{ width: 28, height: 28, borderRadius: 8 }} />
            <h3 className="modal-title">{dict.settings}</h3>
          </div>
          <button type="button" className="icon-btn" onClick={requestClose} aria-label={dict.cancel}>
            <IconClose size={18} />
          </button>
        </div>

        <div className="settings-atelier-body">
          <nav className="settings-nav" aria-label="Settings sections">
            {navTabs.map((item) => (
              <button
                key={item.id}
                type="button"
                className={`settings-nav-item ${tab === item.id ? 'active' : ''}`}
                onClick={() => setTab(item.id)}
              >
                {item.icon}
                <span>{item.label}</span>
                {item.badge && <span className="settings-nav-badge">{item.badge}</span>}
              </button>
            ))}
          </nav>

          <div className="settings-pane">
            {tab === 'sync' && (
              <>
                <div className="sync-hero-card">
                  <div className="sync-hero-top" style={{ alignItems: 'center' }}>
                    <div className="sync-status-pill">
                      <span className={`sync-dot ${totalSyncChannels > 0 ? 'active' : ''}`} />
                      <span>
                        {totalSyncChannels > 0
                          ? `${dict.syncReady} (${totalSyncChannels})`
                          : dict.syncNotConfigured}
                      </span>
                    </div>
                    <button
                      type="button"
                      className="pill-btn primary"
                      disabled={syncing || totalSyncChannels === 0}
                      onClick={() => void handleSyncAllNow()}
                    >
                      <IconSync size={15} className={syncing ? 'spin-icon' : undefined} />
                      <span>{syncing ? dict.syncing : dict.syncNow}</span>
                    </button>
                  </div>

                  {lastRun && (
                    <div className="sync-run-banner">
                      {lastRun.results.map((r) => (
                        <div key={r.backendId} className="sync-run-row">
                          <strong>{r.backendName}</strong>
                          {r.ok ? (
                            <span className="sync-ok-text">
                              ↑{r.uploaded} · ↓{r.downloaded} · ⇄{r.merged} · ={r.unchanged}
                            </span>
                          ) : (
                            <span className="sync-err-text">{r.error}</span>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                {/* STORAGE SYNC (WebDAV / S3) */}
                <div className="settings-card">
                  <div className="settings-row" style={{ flexWrap: 'wrap' }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                      <IconServer size={16} />
                      <span className="settings-card-title">{dict.syncBackendsTitle}</span>
                    </div>
                    <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                      <button
                        type="button"
                        className="pill-btn subtle"
                        style={{ height: 32, fontSize: 12.5 }}
                        onClick={() => setProfileForm({ ...EMPTY_WEBDAV })}
                      >
                        <IconPlus size={14} /> {dict.syncAddWebdav}
                      </button>
                      <button
                        type="button"
                        className="pill-btn subtle"
                        style={{ height: 32, fontSize: 12.5 }}
                        onClick={() => setProfileForm({ ...EMPTY_S3 })}
                      >
                        <IconPlus size={14} /> {dict.syncAddS3}
                      </button>
                    </div>
                  </div>

                  {profileForm && (
                    <div className="sync-form-panel">
                      <div className="settings-row">
                        <strong style={{ fontSize: 13.5 }}>
                          {profileForm.kind === 'webdav' ? 'WebDAV' : 'S3'}
                        </strong>
                        {profileForm.kind === 'webdav' && !profileForm.id && (
                          <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                            <button
                              type="button"
                              className="pill-btn subtle"
                              style={{ height: 26, fontSize: 11.5, padding: '0 9px' }}
                              onClick={() =>
                                setProfileForm((f) =>
                                  f ? { ...f, name: '坚果云 Nutstore', url: 'https://dav.jianguoyun.com/dav/', remotePath: 'OhMyNotes' } : f
                                )
                              }
                            >
                              坚果云
                            </button>
                            <button
                              type="button"
                              className="pill-btn subtle"
                              style={{ height: 26, fontSize: 11.5, padding: '0 9px' }}
                              onClick={() =>
                                setProfileForm((f) =>
                                  f ? { ...f, name: 'Nextcloud', url: 'https://cloud.example.com/remote.php/dav/files/user/', remotePath: 'OhMyNotes' } : f
                                )
                              }
                            >
                              Nextcloud
                            </button>
                          </div>
                        )}
                      </div>

                      <div className="sync-form-grid">
                        <label className="form-field">
                          <span>{dict.profileNameLabel}</span>
                          <input
                            className="field-input"
                            value={profileForm.name}
                            onChange={(e) => setProfileForm({ ...profileForm, name: e.target.value })}
                          />
                        </label>

                        {profileForm.kind === 'webdav' ? (
                          <>
                            <label className="form-field full">
                              <span>{dict.webdavUrl}</span>
                              <input
                                className="field-input"
                                placeholder="https://dav.jianguoyun.com/dav/"
                                value={profileForm.url}
                                onChange={(e) => setProfileForm({ ...profileForm, url: e.target.value })}
                              />
                            </label>
                            <label className="form-field">
                              <span>{dict.webdavUser}</span>
                              <input
                                className="field-input"
                                value={profileForm.username}
                                onChange={(e) => setProfileForm({ ...profileForm, username: e.target.value })}
                              />
                            </label>
                            <label className="form-field">
                              <span>{dict.webdavPass}</span>
                              <input
                                className="field-input"
                                type="password"
                                placeholder={profileForm.id ? dict.keepExistingSecret : ''}
                                value={profileForm.password}
                                onChange={(e) => setProfileForm({ ...profileForm, password: e.target.value })}
                              />
                            </label>
                            <label className="form-field full">
                              <span>{dict.webdavPath}</span>
                              <input
                                className="field-input"
                                placeholder="OhMyNotes"
                                value={profileForm.remotePath}
                                onChange={(e) => setProfileForm({ ...profileForm, remotePath: e.target.value })}
                              />
                            </label>
                          </>
                        ) : (
                          <>
                            <label className="form-field full">
                              <span>{dict.s3Endpoint}</span>
                              <input
                                className="field-input"
                                placeholder="https://<account>.r2.cloudflarestorage.com"
                                value={profileForm.endpoint}
                                onChange={(e) => setProfileForm({ ...profileForm, endpoint: e.target.value })}
                              />
                            </label>
                            <label className="form-field">
                              <span>{dict.s3Bucket}</span>
                              <input
                                className="field-input"
                                value={profileForm.bucket}
                                onChange={(e) => setProfileForm({ ...profileForm, bucket: e.target.value })}
                              />
                            </label>
                            <label className="form-field">
                              <span>{dict.s3Region}</span>
                              <input
                                className="field-input"
                                placeholder="auto"
                                value={profileForm.region}
                                onChange={(e) => setProfileForm({ ...profileForm, region: e.target.value })}
                              />
                            </label>
                            <label className="form-field">
                              <span>{dict.s3AccessKey}</span>
                              <input
                                className="field-input"
                                placeholder={profileForm.id ? dict.keepExistingSecret : ''}
                                value={profileForm.accessKey}
                                onChange={(e) => setProfileForm({ ...profileForm, accessKey: e.target.value })}
                              />
                            </label>
                            <label className="form-field">
                              <span>{dict.s3SecretKey}</span>
                              <input
                                className="field-input"
                                type="password"
                                placeholder={profileForm.id ? dict.keepExistingSecret : ''}
                                value={profileForm.secretKey}
                                onChange={(e) => setProfileForm({ ...profileForm, secretKey: e.target.value })}
                              />
                            </label>
                            <label className="form-field full">
                              <span>{dict.s3Prefix}</span>
                              <input
                                className="field-input"
                                placeholder="oh-my-notes"
                                value={profileForm.prefix}
                                onChange={(e) => setProfileForm({ ...profileForm, prefix: e.target.value })}
                              />
                            </label>
                            <div className="full">
                              <ToggleRow
                                title={dict.s3PathStyle}
                                checked={profileForm.pathStyle}
                                onToggle={() => setProfileForm({ ...profileForm, pathStyle: !profileForm.pathStyle })}
                              />
                            </div>
                          </>
                        )}
                      </div>

                      <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 10 }}>
                        <button type="button" className="pill-btn subtle" onClick={() => setProfileForm(null)}>
                          {dict.cancel}
                        </button>
                        <button type="button" className="pill-btn primary" onClick={() => void handleSaveProfile()}>
                          <IconCheck size={14} /> {dict.syncSaveProfile}
                        </button>
                      </div>
                    </div>
                  )}

                  {(!syncOverview || syncOverview.profiles.length === 0) && !profileForm ? (
                    <div className="settings-empty-note">{dict.syncNoBackends}</div>
                  ) : (
                    <div className="sync-profile-list">
                      {(syncOverview?.profiles || []).map((p) => {
                        const testRes = testResults[p.id];
                        return (
                          <div key={p.id} className="sync-profile-card">
                            <div className="settings-row">
                              <div style={{ minWidth: 0, flex: 1 }}>
                                <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                                  <strong style={{ fontSize: 14 }}>{p.name}</strong>
                                  <span className="sync-kind-tag">{p.kind.toUpperCase()}</span>
                                  <span className={`sync-state-tag ${p.enabled ? 'on' : ''}`}>
                                    {p.enabled ? dict.syncEnabled : dict.syncDisabled}
                                  </span>
                                </div>
                                <div className="sync-profile-meta">
                                  {p.webdav && `${p.webdav.url} · /${p.webdav.remotePath || ''}`}
                                  {p.s3 && `${p.s3.endpoint} · ${p.s3.bucket}${p.s3.prefix ? `/${p.s3.prefix}` : ''}`}
                                  {p.oauth && `${p.oauth.accountEmail || p.kind} · ${p.oauth.remotePath}`}
                                </div>
                                <div className="sync-profile-stats">
                                  <span>
                                    {p.state.syncedFileCount} {dict.syncFilesSynced}
                                  </span>
                                  <span>·</span>
                                  <span>
                                    {p.state.lastSuccessAt ? formatTime(p.state.lastSuccessAt) : dict.syncNever}
                                  </span>
                                </div>
                                {(testRes || p.state.lastError) && (
                                  <div className={testRes?.ok ? 'sync-ok-text' : 'sync-err-text'} style={{ marginTop: 4, fontSize: 12 }}>
                                    {testRes ? testRes.message : p.state.lastError}
                                  </div>
                                )}
                              </div>
                              <button
                                type="button"
                                role="switch"
                                aria-checked={p.enabled}
                                aria-label={p.name}
                                className={`toggle-switch ${p.enabled ? 'on' : ''}`}
                                onClick={async () => {
                                  try {
                                    const ov = await api.syncToggleProfile(p.id, !p.enabled);
                                    applySyncOverview(ov);
                                  } catch (e) {
                                    onToast(e instanceof Error ? e.message : String(e));
                                  }
                                }}
                              >
                                <span className="toggle-knob" />
                              </button>
                            </div>

                            <div className="sync-profile-actions">
                              <button
                                type="button"
                                className="pill-btn subtle"
                                style={{ height: 30, fontSize: 12 }}
                                disabled={testingId === p.id}
                                onClick={() => void handleTestProfile(p.id)}
                              >
                                {testingId === p.id ? dict.syncTesting : dict.syncTest}
                              </button>
                              {(p.kind === 'webdav' || p.kind === 's3') && (
                                <button
                                  type="button"
                                  className="pill-btn subtle"
                                  style={{ height: 30, fontSize: 12 }}
                                  onClick={() => handleEditProfile(p)}
                                >
                                  {dict.edit}
                                </button>
                              )}
                              <button
                                type="button"
                                className="pill-btn danger"
                                style={{ height: 30, fontSize: 12 }}
                                onClick={async () => {
                                  try {
                                    const ov = await api.syncDeleteProfile(p.id);
                                    applySyncOverview(ov);
                                  } catch (e) {
                                    onToast(e instanceof Error ? e.message : String(e));
                                  }
                                }}
                              >
                                <IconTrash size={13} /> {dict.delete}
                              </button>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>

                {/* GLOBAL SYNC POLICY & E2EE */}
                {syncOverview && (
                  <div className="settings-card">
                    <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                      <IconShield size={16} />
                      <span className="settings-card-title">{dict.syncPolicyTitle}</span>
                    </div>

                    <div className="sync-form-grid">
                      <label className="form-field">
                        <span>{dict.syncDirectionLabel}</span>
                        <select
                          className="field-input"
                          value={syncOverview.settings.direction}
                          onChange={(e) => void handleGlobalSyncPatch({ direction: e.target.value })}
                        >
                          <option value="bidirectional">{dict.dirBidirectional}</option>
                          <option value="incremental_push_only">{dict.dirPushOnly}</option>
                          <option value="incremental_pull_only">{dict.dirPullOnly}</option>
                          <option value="incremental_push_and_delete">{dict.dirPushDelete}</option>
                          <option value="incremental_pull_and_delete">{dict.dirPullDelete}</option>
                        </select>
                      </label>

                      <label className="form-field">
                        <span>{dict.syncConflictLabel}</span>
                        <select
                          className="field-input"
                          value={syncOverview.settings.conflict}
                          onChange={(e) => void handleGlobalSyncPatch({ conflict: e.target.value })}
                        >
                          <option value="smart_merge">{dict.confSmartMerge}</option>
                          <option value="keep_both">{dict.confKeepBoth}</option>
                          <option value="keep_newer">{dict.confKeepNewer}</option>
                          <option value="keep_larger">{dict.confKeepLarger}</option>
                          <option value="keep_local">{dict.confKeepLocal}</option>
                          <option value="keep_remote">{dict.confKeepRemote}</option>
                        </select>
                      </label>
                    </div>

                    <ToggleRow
                      title={dict.syncE2eeLabel}
                      borderTop
                      checked={syncOverview.settings.encryptionMode === 'omn_e2ee'}
                      onToggle={() =>
                        void handleGlobalSyncPatch({
                          encryptionMode:
                            syncOverview.settings.encryptionMode === 'omn_e2ee' ? 'none' : 'omn_e2ee',
                        })
                      }
                    />

                    {syncOverview.settings.encryptionMode === 'omn_e2ee' && (
                      <div className="sync-form-panel">
                        <ToggleRow
                          title={dict.syncEncryptNamesLabel}
                          checked={syncOverview.settings.encryptFilenames}
                          onToggle={() =>
                            void handleGlobalSyncPatch({
                              encryptFilenames: !syncOverview.settings.encryptFilenames,
                            })
                          }
                        />
                        <div style={{ marginTop: 8 }}>
                          <div className="settings-row" style={{ marginBottom: 6 }}>
                            <span style={{ fontSize: 12.5, fontWeight: 600 }}>{dict.syncPassphraseLabel}</span>
                            {syncOverview.settings.hasPassphrase && (
                              <span className="sync-state-tag on">{dict.syncPassphraseSet}</span>
                            )}
                          </div>
                          <div className="inline-field-row">
                            <input
                              className="field-input"
                              type="password"
                              placeholder={dict.syncPassphrasePlaceholder}
                              value={passphraseInput}
                              onChange={(e) => setPassphraseInput(e.target.value)}
                            />
                            <button
                              type="button"
                              className="pill-btn primary"
                              disabled={!passphraseInput.trim()}
                              onClick={async () => {
                                const ok = await handleGlobalSyncPatch({ passphrase: passphraseInput.trim() });
                                if (ok) {
                                  setPassphraseInput('');
                                  onToast(dict.saved);
                                }
                              }}
                            >
                              {dict.confirm}
                            </button>
                          </div>
                        </div>
                      </div>
                    )}

                    <div style={{ paddingTop: 10, borderTop: '1px solid var(--line-subtle)' }}>
                      <div className="settings-row">
                        <span style={{ fontSize: 13.5, fontWeight: 580 }}>{dict.syncAutoIntervalLabel}</span>
                      </div>
                      <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', marginTop: 8 }}>
                        {[0, 5, 15, 30, 60].map((mins) => (
                          <button
                            key={mins}
                            type="button"
                            className={`pill-btn ${syncOverview.settings.autoSyncMins === mins ? 'primary' : 'subtle'}`}
                            style={{ height: 32, fontSize: 12.5 }}
                            onClick={() => void handleGlobalSyncPatch({ autoSyncMins: mins })}
                          >
                            {mins === 0 ? dict.syncManualOnly : `${mins} ${dict.minUnit}`}
                          </button>
                        ))}
                      </div>
                    </div>

                    <ToggleRow
                      title={dict.syncOnSaveLabel}
                      borderTop
                      checked={syncOverview.settings.syncOnSave}
                      onToggle={() =>
                        void handleGlobalSyncPatch({ syncOnSave: !syncOverview.settings.syncOnSave })
                      }
                    />

                    <ToggleRow
                      title={dict.syncPreferRemoteHistoryLabel}
                      desc={dict.syncPreferRemoteHistoryDesc}
                      borderTop
                      checked={Boolean(syncOverview.settings.preferRemoteHistory)}
                      onToggle={() =>
                        void handleGlobalSyncPatch({
                          preferRemoteHistory: !syncOverview.settings.preferRemoteHistory,
                        })
                      }
                    />

                    {syncOverview.settings.preferRemoteHistory && (
                      <div style={{ paddingTop: 10, borderTop: '1px solid var(--line-subtle)' }}>
                        <div className="settings-row">
                          <span style={{ fontSize: 13.5, fontWeight: 580 }}>{dict.syncLocalHistoryKeepLabel}</span>
                        </div>
                        <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', marginTop: 8 }}>
                          {[1, 3, 5, 10, 20, 50].map((cnt) => (
                            <button
                              key={cnt}
                              type="button"
                              className={`pill-btn ${(syncOverview.settings.localHistoryKeepCount || 10) === cnt ? 'primary' : 'subtle'}`}
                              style={{ height: 32, fontSize: 12.5 }}
                              onClick={() => void handleGlobalSyncPatch({ localHistoryKeepCount: cnt })}
                            >
                              {dict.syncCopiesUnit ? `${cnt} ${dict.syncCopiesUnit}` : `${cnt}`}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    <ToggleRow
                      title={dict.syncUnderscoreLabel}
                      borderTop
                      checked={syncOverview.settings.syncUnderscoreItems}
                      onToggle={() =>
                        void handleGlobalSyncPatch({
                          syncUnderscoreItems: !syncOverview.settings.syncUnderscoreItems,
                        })
                      }
                    />

                    <div style={{ paddingTop: 10, borderTop: '1px solid var(--line-subtle)' }}>
                      <div className="settings-row">
                        <span style={{ fontSize: 13.5, fontWeight: 580 }}>{dict.syncProtectLabel}</span>
                        <strong>{syncOverview.settings.protectModifyPercentage}%</strong>
                      </div>
                      <input
                        type="range"
                        className="studio-range"
                        aria-label={dict.syncProtectLabel}
                        min={10}
                        max={100}
                        step={5}
                        value={syncOverview.settings.protectModifyPercentage}
                        style={{
                          width: '100%',
                          ['--range-pct' as string]: `${Math.round(((syncOverview.settings.protectModifyPercentage - 10) / 90) * 100)}%`,
                        }}
                        onChange={(e) =>
                          void handleGlobalSyncPatch({ protectModifyPercentage: parseInt(e.target.value, 10) })
                        }
                      />
                      <div style={{ fontSize: 12, color: 'var(--ink-muted)', marginTop: 4, lineHeight: 1.45 }}>
                        {dict.syncProtectDesc}
                      </div>
                    </div>
                  </div>
                )}

                {/* DESKTOP <-> ANDROID SYNC BUNDLE TRANSFER */}
                <div className="settings-card">
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                    <IconDownload size={16} />
                    <span className="settings-card-title">{dict.syncTransferTitle}</span>
                  </div>

                  <textarea
                    className="field-input"
                    rows={2}
                    placeholder={dict.syncPayloadPlaceholder}
                    value={bundleImportText}
                    onChange={(e) => setBundleImportText(e.target.value)}
                    style={{ resize: 'vertical', fontFamily: 'var(--font-mono)', fontSize: 12 }}
                  />
                  <div className="inline-field-row" style={{ flexWrap: 'wrap' }}>
                    <input
                      className="field-input"
                      type="password"
                      style={{ flex: 1, minWidth: 160 }}
                      placeholder={dict.syncBundlePassPlaceholder}
                      value={bundleImportPass}
                      onChange={(e) => setBundleImportPass(e.target.value)}
                    />
                    <button
                      type="button"
                      className="pill-btn subtle"
                      onClick={async () => {
                        try {
                          const clip = await api.readClipboard();
                          if (clip.text) setBundleImportText(clip.text);
                        } catch (e) {
                          onToast(e instanceof Error ? e.message : String(e));
                        }
                      }}
                    >
                      {dict.syncPasteClipboard}
                    </button>
                    <button
                      type="button"
                      className="pill-btn primary"
                      disabled={!bundleImportText.trim()}
                      onClick={() => void handleImportBundle()}
                    >
                      <IconDownload size={14} /> {dict.syncImportBtn}
                    </button>
                  </div>

                  <div className="inline-field-row" style={{ paddingTop: 10, borderTop: '1px solid var(--line-subtle)', flexWrap: 'wrap' }}>
                    <input
                      className="field-input"
                      type="password"
                      style={{ flex: 1, minWidth: 160 }}
                      placeholder={dict.syncBundlePassPlaceholder}
                      value={bundleExportPass}
                      onChange={(e) => setBundleExportPass(e.target.value)}
                    />
                    <button type="button" className="pill-btn" onClick={() => void handleExportBundle()}>
                      <IconUpload size={14} /> {dict.syncExportBtn}
                    </button>
                  </div>

                  {exportedUri && (
                    <div className="sync-uri-box">
                      <code>{exportedUri}</code>
                      <div style={{ display: 'flex', gap: 8, marginTop: 8 }}>
                        <button
                          type="button"
                          className="pill-btn subtle"
                          style={{ height: 30, fontSize: 12 }}
                          onClick={async () => {
                            try {
                              await api.copyText(exportedUri);
                              onToast(dict.copiedToast);
                            } catch (e) {
                              onToast(e instanceof Error ? e.message : String(e));
                            }
                          }}
                        >
                          <IconCopy size={13} /> {dict.copyLabel}
                        </button>
                        <button
                          type="button"
                          className="pill-btn subtle"
                          style={{ height: 30, fontSize: 12 }}
                          onClick={() => void api.shareText('Oh My Notes Sync Config', exportedUri)}
                        >
                          <IconShare size={13} /> {dict.shareDoc}
                        </button>
                      </div>
                    </div>
                  )}
                </div>

                {/* LOCAL BACKUP (.zip) — matching desktop Page::Sync */}
                <div className="settings-card">
                  <div className="settings-row" style={{ flexWrap: 'wrap' }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                      <IconHardDrive size={16} />
                      <span className="settings-card-title">{dict.backupTitle}</span>
                    </div>
                    <button
                      type="button"
                      className="pill-btn primary"
                      style={{ height: 32, fontSize: 12.5 }}
                      disabled={backupBusy}
                      onClick={() => void handleCreateBackup()}
                    >
                      <IconPlus size={14} /> {backupBusy ? dict.backupCreating : dict.backupCreateBtn}
                    </button>
                  </div>

                  {backups.length === 0 ? (
                    <div className="settings-empty-note">{dict.backupEmpty}</div>
                  ) : (
                    <div className="sync-profile-list">
                      {backups.map((b) => (
                        <div key={b.fileName} className="sync-profile-card">
                          <div className="settings-row" style={{ flexWrap: 'wrap' }}>
                            <div style={{ minWidth: 0, flex: 1 }}>
                              <strong style={{ fontSize: 13.5, wordBreak: 'break-all' }}>{b.fileName}</strong>
                              <div className="sync-profile-stats">
                                <span>{formatTime(b.createdAt)}</span>
                                <span>·</span>
                                <span>{b.fileCount} {dict.itemsUnit}</span>
                                <span>·</span>
                                <span>{formatBytes(b.archiveBytes)}</span>
                              </div>
                            </div>
                          </div>
                          <div className="sync-profile-actions">
                            <button
                              type="button"
                              className="pill-btn subtle"
                              style={{ height: 30, fontSize: 12 }}
                              onClick={async () => {
                                try {
                                  await api.shareFile(b.path, b.fileName, 'application/zip');
                                } catch (e) {
                                  onToast(e instanceof Error ? e.message : String(e));
                                }
                              }}
                            >
                              <IconShare size={13} /> {dict.backupShare}
                            </button>
                            <button
                              type="button"
                              className="pill-btn subtle"
                              style={{ height: 30, fontSize: 12 }}
                              disabled={backupBusy}
                              onClick={async () => {
                                if (backupBusy) return;
                                setBackupBusy(true);
                                try {
                                  await api.backupRestore(b.fileName);
                                  if (!mountedRef.current) return;
                                  if (onBackupRestored) {
                                    onBackupRestored();
                                  } else {
                                    onRefreshLibrary();
                                  }
                                  onToast(dict.backupRestored);
                                } catch (e) {
                                  if (mountedRef.current) onToast(e instanceof Error ? e.message : String(e));
                                } finally {
                                  if (mountedRef.current) setBackupBusy(false);
                                }
                              }}
                            >
                              <IconRestore size={13} /> {dict.backupRestore}
                            </button>
                            <button
                              type="button"
                              className="pill-btn danger"
                              style={{ height: 30, fontSize: 12 }}
                              disabled={backupBusy}
                              onClick={async () => {
                                if (backupBusy) return;
                                setBackupBusy(true);
                                try {
                                  const list = await api.backupDelete(b.fileName);
                                  if (mountedRef.current) setBackups(list);
                                } catch (e) {
                                  if (mountedRef.current) onToast(e instanceof Error ? e.message : String(e));
                                } finally {
                                  if (mountedRef.current) setBackupBusy(false);
                                }
                              }}
                            >
                              <IconTrash size={13} /> {dict.delete}
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                {/* CLOUDFLARE WORKERS SYNC — matching desktop src/cloud/ui/page.rs */}
                <div className="settings-card">
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                    <IconCloud size={16} />
                    <span className="settings-card-title">{dict.syncCloudTitle}</span>
                  </div>

                  {syncOverview?.cloud.connected ? (
                    <div className="sync-profile-card">
                      <div className="settings-row" style={{ flexWrap: 'wrap' }}>
                        <div>
                          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                            <strong style={{ fontSize: 14 }}>{syncOverview.cloud.serverUrl}</strong>
                            {syncOverview.cloud.e2eeEnabled && (
                              <span className="sync-kind-tag">
                                {syncOverview.cloud.e2eeLocked ? 'E2EE LOCKED' : 'E2EE'}
                              </span>
                            )}
                          </div>
                          <div className="sync-profile-meta">
                            {syncOverview.cloud.userName || syncOverview.cloud.userEmail}
                          </div>
                        </div>
                        <button
                          type="button"
                          className="pill-btn danger"
                          style={{ height: 32, fontSize: 12.5 }}
                          disabled={cloudBusy}
                          onClick={() => void handleCloudSignOut()}
                        >
                          {dict.syncCloudDisconnect}
                        </button>
                      </div>

                      {syncOverview.cloud.e2eeLocked && (
                        <div className="inline-field-row" style={{ marginTop: 10 }}>
                          <input
                            className="field-input"
                            type="password"
                            placeholder={dict.syncCloudE2eePassPlaceholder}
                            value={cloudE2eePass}
                            onChange={(e) => setCloudE2eePass(e.target.value)}
                          />
                          <button
                            type="button"
                            className="pill-btn primary"
                            disabled={cloudBusy}
                            onClick={() => void handleCloudUnlock()}
                          >
                            {dict.syncCloudUnlock}
                          </button>
                        </div>
                      )}
                    </div>
                  ) : (
                    <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                      <input
                        className="field-input"
                        placeholder={dict.syncCloudPlaceholder}
                        value={pairingInput}
                        onChange={(e) => setPairingInput(e.target.value)}
                      />
                      <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                        <button
                          type="button"
                          className="pill-btn subtle"
                          onClick={async () => {
                            try {
                              const clip = await api.readClipboard();
                              if (clip.text) setPairingInput(clip.text);
                            } catch (e) {
                              onToast(e instanceof Error ? e.message : String(e));
                            }
                          }}
                        >
                          {dict.syncPasteClipboard}
                        </button>
                        <button
                          type="button"
                          className="pill-btn primary"
                          disabled={cloudBusy || !pairingInput.trim()}
                          onClick={() => void handleCloudConnect()}
                        >
                          {dict.syncCloudConnect}
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              </>
            )}

            {tab === 'general' && (
              <>
                <div className="settings-card">
                  <div className="settings-card-title">{dict.settingsLanguage}</div>
                  <SegmentedControl<LanguageMode>
                    options={[
                      { value: 'system', label: dict.langSystem },
                      { value: 'zh', label: dict.langZh },
                      { value: 'en', label: dict.langEn },
                    ]}
                    value={prefs.language}
                    onChange={(language) => onUpdatePrefs({ language })}
                    fullWidth
                    size="md"
                    ariaLabel={dict.settingsLanguage}
                  />
                </div>

                <div className="settings-card">
                  <div className="settings-card-title">{dict.deviceNameLabel}</div>
                  <div className="inline-field-row">
                    <input
                      className="field-input"
                      value={deviceNameInput}
                      onChange={(e) => setDeviceNameInput(e.target.value)}
                    />
                    <button
                      type="button"
                      className="pill-btn primary"
                      disabled={!deviceNameInput.trim()}
                      onClick={() => void handleCorePatch({ deviceName: deviceNameInput.trim() })}
                    >
                      {dict.deviceNameSave}
                    </button>
                  </div>
                </div>

                <div className="settings-card">
                  <div className="settings-card-title">{dict.defaultFormatLabel}</div>
                  <SegmentedControl<DefaultNewFormat>
                    options={[
                      { value: 'xml', label: dict.defaultFormatXml },
                      { value: 'md', label: dict.defaultFormatMd },
                    ]}
                    value={prefs.defaultNewFormat}
                    onChange={(defaultNewFormat) => onUpdatePrefs({ defaultNewFormat })}
                    fullWidth
                    size="md"
                    ariaLabel={dict.defaultFormatLabel}
                  />

                  <ToggleRow
                    title={dict.hapticsLabel}
                    borderTop
                    checked={prefs.haptics}
                    onToggle={() => onUpdatePrefs({ haptics: !prefs.haptics })}
                  />
                  <ToggleRow
                    title={dict.autoSaveLabel}
                    borderTop
                    checked={prefs.autoSave}
                    onToggle={() => onUpdatePrefs({ autoSave: !prefs.autoSave })}
                  />
                </div>
              </>
            )}

            {tab === 'appearance' && (
              <AppearanceControls
                dict={dict}
                prefs={prefs}
                mode="full"
                onUpdatePrefs={onUpdatePrefs}
              />
            )}

            {tab === 'editing' && (
              <div className="settings-card">
                <ToggleRow
                  title={dict.mdShortcutsLabel}
                  checked={prefs.mdShortcuts}
                  onToggle={() => onUpdatePrefs({ mdShortcuts: !prefs.mdShortcuts })}
                />
                <ToggleRow
                  title={dict.codeWrapLabel}
                  borderTop
                  checked={prefs.codeWrap}
                  onToggle={() => onUpdatePrefs({ codeWrap: !prefs.codeWrap })}
                />
                <ToggleRow
                  title={dict.codeLinesLabel}
                  borderTop
                  checked={prefs.codeLineNumbers}
                  onToggle={() => onUpdatePrefs({ codeLineNumbers: !prefs.codeLineNumbers })}
                />
                <ToggleRow
                  title={dict.cjkSpacingLabel}
                  borderTop
                  checked={prefs.cjkSpacing}
                  onToggle={() => onUpdatePrefs({ cjkSpacing: !prefs.cjkSpacing })}
                />
                <ToggleRow
                  title={dict.liveMermaidLabel}
                  borderTop
                  checked={prefs.liveMermaid}
                  onToggle={() => onUpdatePrefs({ liveMermaid: !prefs.liveMermaid })}
                />
                <ToggleRow
                  title={dict.showDocInfoLabel}
                  borderTop
                  checked={prefs.showDocInfo}
                  onToggle={() => onUpdatePrefs({ showDocInfo: !prefs.showDocInfo })}
                />
                <ToggleRow
                  title={dict.paragraphFocusLabel}
                  borderTop
                  checked={prefs.paragraphFocus}
                  onToggle={() => onUpdatePrefs({ paragraphFocus: !prefs.paragraphFocus })}
                />
              </div>
            )}

            {tab === 'history' && coreSettings && (
              <>
                <div className="settings-card">
                  <ToggleRow
                    title={dict.localHistoryLabel}
                    checked={coreSettings.localHistory}
                    onToggle={() => void handleCorePatch({ localHistory: !coreSettings.localHistory })}
                  />

                  <div style={{ paddingTop: 10, borderTop: '1px solid var(--line-subtle)' }}>
                    <div className="settings-card-title" style={{ marginBottom: 8 }}>{dict.historyRetentionLabel}</div>
                    <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                      {[0, 7, 30, 90, 180, 365].map((days) => (
                        <button
                          key={days}
                          type="button"
                          className={`pill-btn ${coreSettings.historyRetentionDays === days ? 'primary' : 'subtle'}`}
                          style={{ height: 32, fontSize: 12.5 }}
                          onClick={() => void handleCorePatch({ historyRetentionDays: days })}
                        >
                          {days === 0 ? dict.retentionForever : `${days} ${dict.retentionDays}`}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="settings-row" style={{ paddingTop: 10, borderTop: '1px solid var(--line-subtle)', flexWrap: 'wrap' }}>
                    <div>
                      <div style={{ fontSize: 13.5, fontWeight: 580 }}>{dict.historyUsageLabel}</div>
                      <div style={{ fontSize: 12.5, color: 'var(--ink-muted)' }}>
                        {coreSettings.historyFiles} {dict.itemsUnit} · {formatBytes(coreSettings.historyBytes)}
                      </div>
                    </div>
                    <button
                      type="button"
                      className="pill-btn danger"
                      style={{ height: 34, fontSize: 12.5 }}
                      onClick={async () => {
                        try {
                          const next = await api.clearHistory();
                          setCoreSettings(next);
                          onToast(dict.historyCleared);
                        } catch (e) {
                          onToast(e instanceof Error ? e.message : String(e));
                        }
                      }}
                    >
                      <IconTrash size={14} /> {dict.clearHistoryBtn}
                    </button>
                  </div>
                </div>

                <div className="settings-card">
                  <div className="settings-card-title">{dict.trashRetentionLabel}</div>
                  <SegmentedControl<'7' | '14' | '30'>
                    options={[
                      { value: '7', label: `7 ${dict.retentionDays}` },
                      { value: '14', label: `14 ${dict.retentionDays}` },
                      { value: '30', label: `30 ${dict.retentionDays}` },
                    ]}
                    value={String(coreSettings.trashDays) as '7' | '14' | '30'}
                    onChange={(v) => void handleCorePatch({ trashDays: Number(v) })}
                    fullWidth
                    size="md"
                    ariaLabel={dict.trashRetentionLabel}
                  />
                  <div className="settings-row" style={{ paddingTop: 10, borderTop: '1px solid var(--line-subtle)' }}>
                    <span style={{ fontSize: 13, color: 'var(--ink-secondary)' }}>
                      {dict.trash}: {libraryInfo?.trashCount ?? 0} {dict.itemsUnit}
                    </span>
                    <button
                      type="button"
                      className="pill-btn danger"
                      style={{ height: 34, fontSize: 12.5 }}
                      disabled={(libraryInfo?.trashCount ?? 0) === 0}
                      onClick={async () => {
                        try {
                          await api.emptyTrash();
                          onRefreshLibrary();
                          onToast(dict.trashCleared);
                        } catch (e) {
                          onToast(e instanceof Error ? e.message : String(e));
                        }
                      }}
                    >
                      <IconTrash size={14} /> {dict.emptyTrash}
                    </button>
                  </div>
                </div>
              </>
            )}

            {tab === 'network' && (
              <>
                <div className="settings-card">
                  <div className="settings-card-title">{dict.syncProxyLabel}</div>
                  <div className="inline-field-row">
                    <input
                      className="field-input"
                      placeholder={dict.syncProxyPlaceholder}
                      value={proxyInput}
                      onChange={(e) => setProxyInput(e.target.value)}
                    />
                    <button
                      type="button"
                      className="pill-btn primary"
                      onClick={() => void handleCorePatch({ syncProxy: proxyInput.trim() })}
                    >
                      {dict.confirm}
                    </button>
                  </div>

                  <ToggleRow
                    title={dict.remoteImagesLabel}
                    borderTop
                    checked={prefs.remoteImages}
                    onToggle={() => onUpdatePrefs({ remoteImages: !prefs.remoteImages })}
                  />
                </div>

                {libraryInfo && (
                  <div className="settings-card">
                    <div className="backup-stats-grid">
                      <div className="backup-stat-cell">
                        <span>{dict.notesCount}</span>
                        <strong>{libraryInfo.noteCount}</strong>
                      </div>
                      <div className="backup-stat-cell">
                        <span>{dict.boardsCount}</span>
                        <strong>{libraryInfo.boardCount}</strong>
                      </div>
                      <div className="backup-stat-cell">
                        <span>{dict.databasesCount}</span>
                        <strong>{libraryInfo.databaseCount}</strong>
                      </div>
                      <div className="backup-stat-cell">
                        <span>{dict.storageUsed}</span>
                        <strong>{formatBytes(libraryInfo.totalBytes)}</strong>
                      </div>
                    </div>
                    <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap' }}>
                      <button
                        type="button"
                        className="pill-btn subtle"
                        onClick={async () => {
                          try {
                            await api.importGuides(true);
                            onRefreshLibrary();
                            onToast(dict.guidesImported);
                          } catch (e) {
                            onToast(e instanceof Error ? e.message : String(e));
                          }
                        }}
                      >
                        {dict.importGuidesZh}
                      </button>
                      <button
                        type="button"
                        className="pill-btn subtle"
                        onClick={async () => {
                          try {
                            await api.importGuides(false);
                            onRefreshLibrary();
                            onToast(dict.guidesImported);
                          } catch (e) {
                            onToast(e instanceof Error ? e.message : String(e));
                          }
                        }}
                      >
                        {dict.importGuidesEn}
                      </button>
                    </div>
                  </div>
                )}

                <div className="settings-card" style={{ alignItems: 'center', textAlign: 'center', padding: 24 }}>
                  <img
                    src="/branding/app-icon-352.webp"
                    alt="Oh My Notes"
                    style={{ width: 76, height: 76, borderRadius: 20, boxShadow: 'var(--shadow-float)' }}
                  />
                  <h3 style={{ margin: '10px 0 2px', fontSize: 19, fontWeight: 720 }}>{dict.appName}</h3>
                  <div style={{ fontSize: 13, color: 'var(--ink-muted)' }}>
                    v{env?.versionName || '0.0.15'}
                  </div>
                </div>
              </>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
