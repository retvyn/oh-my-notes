import React, { useEffect, useState } from 'react';
import { api } from '../bridge';
import type { Dict } from '../i18n';
import { IconClose, IconCopy, IconHistory, IconPin, IconRestore, IconShare, IconTrash } from '../icons';
import type { DiffLineDto, RichDocumentDto, StudioPrefs, VersionDto } from '../types';
import { AppearanceControls } from './AppearanceControls';

export interface InspectorPanelProps {
  doc: RichDocumentDto | null;
  dict: Dict;
  prefs: StudioPrefs;
  onUpdatePrefs: (patch: Partial<StudioPrefs>) => void;
  onClose: () => void;
  onOpenDoc: (id: string) => void;
  onDocRestored: (next: RichDocumentDto) => void;
  onTogglePin: () => void;
  onTrashCurrent: () => void;
  onFlushBeforeExport?: () => Promise<void> | void;
  onToast: (msg: string) => void;
}

type InspectorTab = 'outline' | 'history' | 'info' | 'style';

function formatTime(secOrMs: number): string {
  if (!secOrMs) return '—';
  const ms = secOrMs < 1e12 ? secOrMs * 1000 : secOrMs;
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

export const InspectorPanel: React.FC<InspectorPanelProps> = ({
  doc,
  dict,
  prefs,
  onUpdatePrefs,
  onClose,
  onOpenDoc,
  onDocRestored,
  onTogglePin,
  onTrashCurrent,
  onFlushBeforeExport,
  onToast,
}) => {
  const [tab, setTab] = useState<InspectorTab>(doc ? 'outline' : 'style');
  const [versions, setVersions] = useState<VersionDto[]>([]);
  const [selectedVer, setSelectedVer] = useState<string | null>(null);
  const [diffLines, setDiffLines] = useState<DiffLineDto[]>([]);
  const [snapLabel, setSnapLabel] = useState('');
  const [loadingVer, setLoadingVer] = useState(false);

  useEffect(() => {
    setSelectedVer(null);
    setDiffLines([]);
  }, [doc?.id]);

  useEffect(() => {
    if (!doc && tab !== 'style') {
      setTab('style');
    }
  }, [doc, tab]);

  useEffect(() => {
    if (!doc || tab !== 'history') return;
    let alive = true;
    setLoadingVer(true);
    api
      .listVersions(doc.id)
      .then((list) => {
        if (alive) setVersions(list);
      })
      .catch(() => {
        if (alive) setVersions([]);
      })
      .finally(() => {
        if (alive) setLoadingVer(false);
      });
    return () => {
      alive = false;
    };
  }, [doc?.id, tab]);

  const handleViewDiff = async (name: string) => {
    if (!doc) return;
    const targetDocId = doc.id;
    if (selectedVer === name) {
      setSelectedVer(null);
      setDiffLines([]);
      return;
    }
    setSelectedVer(name);
    try {
      const lines = await api.getVersionDiff(targetDocId, name);
      setDiffLines(lines);
    } catch {
      setDiffLines([]);
    }
  };

  const handleSaveSnapshot = async () => {
    if (!doc) return;
    try {
      await onFlushBeforeExport?.();
      const list = await api.saveVersionNow(doc.id, snapLabel.trim() || null);
      setVersions(list);
      setSnapLabel('');
      onToast(dict.snapshotSavedToast);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleRestore = async (name: string) => {
    if (!doc) return;
    try {
      const restored = await api.restoreVersion(doc.id, name);
      onDocRestored(restored);
      onToast(dict.restoredToast);
      const list = await api.listVersions(doc.id);
      setVersions(list);
      setSelectedVer(null);
      setDiffLines([]);
    } catch (e) {
      onToast(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <aside className="studio-inspector" aria-label="Document inspector">
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', padding: '12px 14px 4px' }}>
        <span style={{ fontSize: 13.5, fontWeight: 700, color: 'var(--ink-primary)' }}>{dict.inspectorTitle}</span>
        <button type="button" className="icon-btn" style={{ width: 32, height: 32 }} aria-label={dict.cancel} onClick={onClose}>
          <IconClose size={16} />
        </button>
      </div>

      <div className="inspector-tabs">
        {doc && (
          <>
            <button type="button" className={`inspector-tab ${tab === 'outline' ? 'active' : ''}`} onClick={() => setTab('outline')}>
              {dict.outline}
            </button>
            <button type="button" className={`inspector-tab ${tab === 'history' ? 'active' : ''}`} onClick={() => setTab('history')}>
              {dict.history}
            </button>
            <button type="button" className={`inspector-tab ${tab === 'info' ? 'active' : ''}`} onClick={() => setTab('info')}>
              {dict.info}
            </button>
          </>
        )}
        <button type="button" className={`inspector-tab ${tab === 'style' ? 'active' : ''}`} onClick={() => setTab('style')}>
          {dict.style}
        </button>
      </div>

      <div className="inspector-body">
        {tab === 'outline' && (
          <>
            {!doc || doc.outline.length === 0 ? (
              <div style={{ color: 'var(--ink-muted)', fontSize: 13, padding: 10 }}>{dict.noHeadings}</div>
            ) : (
              doc.outline.map((item) => (
                <button
                  key={item.blockId}
                  type="button"
                  className="outline-btn"
                  style={{ paddingLeft: 10 + (item.level - 1) * 14, fontWeight: item.level === 1 ? 650 : 500 }}
                  onClick={() => {
                    const el = document.getElementById(`block-${item.blockId}`);
                    el?.scrollIntoView({ behavior: 'smooth', block: 'center' });
                  }}
                >
                  {item.text}
                </button>
              ))
            )}
          </>
        )}

        {tab === 'history' && doc && (
          <>
            <div className="settings-card" style={{ padding: 12, gap: 8 }}>
              <input
                className="field-input"
                style={{ padding: '7px 10px', fontSize: 13 }}
                value={snapLabel}
                onChange={(e) => setSnapLabel(e.target.value)}
                placeholder={dict.snapshotLabelPlaceholder}
              />
              <button type="button" className="pill-btn primary" style={{ width: '100%' }} onClick={() => void handleSaveSnapshot()}>
                <IconHistory size={15} /> {dict.saveSnapshot}
              </button>
            </div>

            {loadingVer ? (
              <div style={{ fontSize: 13, color: 'var(--ink-muted)', padding: 10 }}>Loading…</div>
            ) : versions.length === 0 ? (
              <div style={{ fontSize: 13, color: 'var(--ink-muted)', padding: 10, lineHeight: 1.5 }}>{dict.noVersions}</div>
            ) : (
              versions.map((v) => (
                <div key={v.name} className="version-card">
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 6 }}>
                    <strong style={{ fontSize: 13 }}>{v.label || formatTime(v.ms)}</strong>
                    <span style={{ fontSize: 11.5, color: 'var(--ink-muted)' }}>{Math.max(1, Math.round(v.size / 1024))} KB</span>
                  </div>
                  {v.label && <div style={{ fontSize: 11.5, color: 'var(--ink-muted)' }}>{formatTime(v.ms)}</div>}
                  <div style={{ display: 'flex', gap: 6, marginTop: 2 }}>
                    <button
                      type="button"
                      className="pill-btn subtle"
                      style={{ height: 28, fontSize: 12, flex: 1 }}
                      onClick={() => void handleViewDiff(v.name)}
                    >
                      {dict.diffTitle}
                    </button>
                    <button
                      type="button"
                      className="pill-btn primary"
                      style={{ height: 28, fontSize: 12 }}
                      onClick={() => void handleRestore(v.name)}
                    >
                      <IconRestore size={13} /> {dict.restore}
                    </button>
                  </div>
                  {selectedVer === v.name && (
                    <div className="diff-box">
                      {diffLines.filter((l) => l.kind !== 'same').length === 0 ? (
                        <div style={{ color: 'var(--ink-muted)' }}>No text changes</div>
                      ) : (
                        diffLines.slice(0, 60).map((line, i) => (
                          <div
                            key={i}
                            className={
                              line.kind === 'added'
                                ? 'diff-line-added'
                                : line.kind === 'removed'
                                ? 'diff-line-removed'
                                : undefined
                            }
                          >
                            {line.kind === 'added' ? '+ ' : line.kind === 'removed' ? '- ' : '  '}
                            {line.text}
                          </div>
                        ))
                      )}
                    </div>
                  )}
                </div>
              ))
            )}
          </>
        )}

        {tab === 'info' && doc && (
          <>
            <div className="settings-card" style={{ padding: 13, gap: 9, fontSize: 13 }}>
              <div className="settings-row">
                <span style={{ color: 'var(--ink-muted)' }}>{dict.wordsLabel}</span>
                <strong>{doc.wordCount}</strong>
              </div>
              <div className="settings-row">
                <span style={{ color: 'var(--ink-muted)' }}>{dict.charsLabel}</span>
                <strong>{doc.charCount}</strong>
              </div>
              <div className="settings-row">
                <span style={{ color: 'var(--ink-muted)' }}>{dict.blocksLabel}</span>
                <strong>{doc.blocks.length}</strong>
              </div>
              <div className="settings-row">
                <span style={{ color: 'var(--ink-muted)' }}>{dict.readTimeLabel}</span>
                <strong>{Math.max(1, Math.ceil(doc.wordCount / 220))} {dict.minUnit}</strong>
              </div>
              <div className="settings-row">
                <span style={{ color: 'var(--ink-muted)' }}>{dict.formatLabel}</span>
                <strong>{doc.markdown ? '.md' : '.xml'}</strong>
              </div>
              <div className="settings-row">
                <span style={{ color: 'var(--ink-muted)' }}>{dict.modifiedLabel}</span>
                <span style={{ fontSize: 12 }}>{formatTime(doc.modified)}</span>
              </div>
            </div>

            <div style={{ display: 'flex', flexDirection: 'column', gap: 7 }}>
              <button
                type="button"
                className="pill-btn"
                style={{ width: '100%', justifyContent: 'flex-start' }}
                onClick={async () => {
                  try {
                    await onFlushBeforeExport?.();
                    const md = await api.exportMarkdown(doc.id);
                    await api.copyText(md);
                    onToast(dict.copiedToast);
                  } catch (e) {
                    onToast(e instanceof Error ? e.message : String(e));
                  }
                }}
              >
                <IconCopy size={15} /> {dict.copyMarkdown}
              </button>
              <button
                type="button"
                className="pill-btn"
                style={{ width: '100%', justifyContent: 'flex-start' }}
                onClick={async () => {
                  try {
                    await onFlushBeforeExport?.();
                    const md = await api.exportMarkdown(doc.id);
                    await api.shareText(doc.title, md);
                  } catch (e) {
                    onToast(e instanceof Error ? e.message : String(e));
                  }
                }}
              >
                <IconShare size={15} /> {dict.shareDoc}
              </button>
              <button
                type="button"
                className="pill-btn"
                style={{ width: '100%', justifyContent: 'flex-start' }}
                onClick={onTogglePin}
              >
                <IconPin size={15} /> {doc.pinned ? dict.unpin : dict.pin}
              </button>
              <button
                type="button"
                className="pill-btn danger"
                style={{ width: '100%', justifyContent: 'flex-start' }}
                onClick={onTrashCurrent}
              >
                <IconTrash size={15} /> {dict.moveToTrash}
              </button>
            </div>

            <div>
              <div style={{ fontSize: 12, fontWeight: 700, color: 'var(--ink-muted)', marginBottom: 8 }}>
                {dict.backlinks} ({doc.backlinks.length})
              </div>
              {doc.backlinks.length === 0 ? (
                <div style={{ fontSize: 12.5, color: 'var(--ink-muted)' }}>{dict.noBacklinks}</div>
              ) : (
                doc.backlinks.map((bl) => (
                  <button
                    key={bl.id}
                    type="button"
                    className="version-card"
                    style={{ width: '100%', textAlign: 'left', marginBottom: 8 }}
                    onClick={() => onOpenDoc(bl.id)}
                  >
                    <strong style={{ fontSize: 13.5 }}>{bl.icon ? `${bl.icon} ` : ''}{bl.title}</strong>
                    <span style={{ fontSize: 12, color: 'var(--ink-muted)' }}>{bl.snippet}</span>
                  </button>
                ))
              )}
            </div>
          </>
        )}

        {tab === 'style' && (
          <AppearanceControls
            dict={dict}
            prefs={prefs}
            mode="compact"
            onUpdatePrefs={onUpdatePrefs}
          />
        )}
      </div>
    </aside>
  );
};
