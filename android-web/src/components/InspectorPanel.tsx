import React, { useEffect, useState } from 'react';
import { api } from '../bridge';
import type { Dict } from '../i18n';
import { IconClose, IconCopy, IconHistory, IconPin, IconRestore, IconShare, IconTrash } from '../icons';
import type {
  CanvasTheme,
  DiffLineDto,
  DocTheme,
  FontPersonality,
  PageWidthMode,
  RichDocumentDto,
  StudioPrefs,
  VersionDto,
} from '../types';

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
  onToast,
}) => {
  const [tab, setTab] = useState<InspectorTab>(doc ? 'outline' : 'style');
  const [versions, setVersions] = useState<VersionDto[]>([]);
  const [selectedVer, setSelectedVer] = useState<string | null>(null);
  const [diffLines, setDiffLines] = useState<DiffLineDto[]>([]);
  const [snapLabel, setSnapLabel] = useState('');
  const [loadingVer, setLoadingVer] = useState(false);

  useEffect(() => {
    if (!doc || tab !== 'history') return;
    setLoadingVer(true);
    api
      .listVersions(doc.id)
      .then((list) => {
        setVersions(list);
      })
      .catch(() => setVersions([]))
      .finally(() => setLoadingVer(false));
  }, [doc?.id, tab]);

  const handleViewDiff = async (name: string) => {
    if (!doc) return;
    if (selectedVer === name) {
      setSelectedVer(null);
      setDiffLines([]);
      return;
    }
    setSelectedVer(name);
    try {
      const lines = await api.getVersionDiff(doc.id, name);
      setDiffLines(lines);
    } catch {
      setDiffLines([]);
    }
  };

  const handleSaveSnapshot = async () => {
    if (!doc) return;
    try {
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

  const canvases: { id: CanvasTheme; label: string; bg: string; paper: string }[] = [
    { id: 'meadow', label: dict.canvasMeadow, bg: 'url(/canvases/studio-meadow.webp) center/cover', paper: 'rgba(253,252,248,0.94)' },
    { id: 'mist', label: dict.canvasMist, bg: 'url(/canvases/studio-mist.webp) center/cover', paper: 'rgba(252,253,252,0.94)' },
    { id: 'paper', label: dict.canvasPaper, bg: '#f2eee5', paper: '#fcfbf7' },
    { id: 'studio', label: dict.canvasStudio, bg: '#f4f5f7', paper: '#ffffff' },
    { id: 'obsidian-dark', label: dict.canvasObsidianDark, bg: '#101216', paper: '#191c23' },
    { id: 'nocturne', label: dict.canvasNocturne, bg: 'url(/canvases/studio-nocturne.webp) center/cover', paper: 'rgba(22,28,38,0.92)' },
  ];

  const docThemes: { id: DocTheme; label: string }[] = [
    { id: 'craft', label: dict.themeCraft },
    { id: 'feishu', label: dict.themeFeishu },
    { id: 'notion', label: dict.themeNotion },
    { id: 'obsidian', label: dict.themeObsidian },
  ];

  const fonts: { id: FontPersonality; label: string }[] = [
    { id: 'sans', label: dict.fontSans },
    { id: 'serif', label: dict.fontSerif },
    { id: 'mono', label: dict.fontMono },
  ];

  const widths: { id: PageWidthMode; label: string }[] = [
    { id: 'narrow', label: dict.widthNarrow },
    { id: 'standard', label: dict.widthStandard },
    { id: 'wide', label: dict.widthWide },
  ];

  return (
    <aside className="studio-inspector" aria-label="Document inspector">
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', padding: '12px 14px 4px' }}>
        <span style={{ fontSize: 13.5, fontWeight: 700, color: 'var(--ink-primary)' }}>{dict.inspectorTitle}</span>
        <button type="button" className="icon-btn" style={{ width: 32, height: 32 }} onClick={onClose}>
          <IconClose size={16} />
        </button>
      </div>

      <div className="inspector-tabs">
        <button type="button" className={`inspector-tab ${tab === 'outline' ? 'active' : ''}`} onClick={() => setTab('outline')}>
          {dict.outline}
        </button>
        <button type="button" className={`inspector-tab ${tab === 'history' ? 'active' : ''}`} onClick={() => setTab('history')}>
          {dict.history}
        </button>
        <button type="button" className={`inspector-tab ${tab === 'info' ? 'active' : ''}`} onClick={() => setTab('info')}>
          {dict.info}
        </button>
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
                  const md = await api.exportMarkdown(doc.id);
                  await api.copyText(md);
                  onToast(dict.copiedToast);
                }}
              >
                <IconCopy size={15} /> {dict.copyMarkdown}
              </button>
              <button
                type="button"
                className="pill-btn"
                style={{ width: '100%', justifyContent: 'flex-start' }}
                onClick={async () => {
                  const md = await api.exportMarkdown(doc.id);
                  await api.shareText(doc.title, md);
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
          <>
            <div>
              <div style={{ fontSize: 12, fontWeight: 700, color: 'var(--ink-muted)', marginBottom: 8 }}>
                {dict.canvasLabel}
              </div>
              <div className="canvas-swatch-grid" style={{ gridTemplateColumns: 'repeat(2, 1fr)' }}>
                {canvases.map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    className={`canvas-card ${prefs.canvas === c.id ? 'active' : ''}`}
                    onClick={() => onUpdatePrefs({ canvas: c.id })}
                  >
                    <div className="canvas-preview" style={{ background: c.bg, height: 48 }}>
                      <div className="canvas-mini-paper" style={{ background: c.paper, height: 26 }} />
                    </div>
                    <div className="canvas-card-label" style={{ fontSize: 11.5 }}>{c.label}</div>
                  </button>
                ))}
              </div>
            </div>

            <div>
              <div style={{ fontSize: 12, fontWeight: 700, color: 'var(--ink-muted)', marginBottom: 8 }}>
                {dict.docThemeLabel}
              </div>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, 1fr)', gap: 7 }}>
                {docThemes.map((t) => (
                  <button
                    key={t.id}
                    type="button"
                    className={`pill-btn ${prefs.docTheme === t.id ? 'primary' : 'subtle'}`}
                    onClick={() => onUpdatePrefs({ docTheme: t.id })}
                  >
                    {t.label}
                  </button>
                ))}
              </div>
            </div>

            <div>
              <div style={{ fontSize: 12, fontWeight: 700, color: 'var(--ink-muted)', marginBottom: 8 }}>
                {dict.fontFamilyLabel}
              </div>
              <div style={{ display: 'flex', gap: 6 }}>
                {fonts.map((f) => (
                  <button
                    key={f.id}
                    type="button"
                    className={`pill-btn ${prefs.font === f.id ? 'primary' : 'subtle'}`}
                    style={{ flex: 1, fontSize: 12 }}
                    onClick={() => onUpdatePrefs({ font: f.id })}
                  >
                    {f.label}
                  </button>
                ))}
              </div>
            </div>

            <div>
              <div className="settings-row" style={{ marginBottom: 6 }}>
                <span style={{ fontSize: 12, fontWeight: 700, color: 'var(--ink-muted)' }}>{dict.fontSizeLabel}</span>
                <strong style={{ fontSize: 13 }}>{prefs.fontSize}px</strong>
              </div>
              <input
                type="range"
                min={14}
                max={21}
                step={1}
                value={prefs.fontSize}
                style={{ width: '100%' }}
                onChange={(e) => onUpdatePrefs({ fontSize: parseInt(e.target.value, 10) })}
              />
            </div>

            <div>
              <div style={{ fontSize: 12, fontWeight: 700, color: 'var(--ink-muted)', marginBottom: 8 }}>
                {dict.pageWidthLabel}
              </div>
              <div style={{ display: 'flex', gap: 6 }}>
                {widths.map((w) => (
                  <button
                    key={w.id}
                    type="button"
                    className={`pill-btn ${prefs.pageWidth === w.id ? 'primary' : 'subtle'}`}
                    style={{ flex: 1, fontSize: 12 }}
                    onClick={() => onUpdatePrefs({ pageWidth: w.id })}
                  >
                    {w.label}
                  </button>
                ))}
              </div>
            </div>
          </>
        )}
      </div>
    </aside>
  );
};
