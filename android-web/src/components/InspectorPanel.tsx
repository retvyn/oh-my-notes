import React, { useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../bridge';
import type { Dict } from '../i18n';
import { IconClose, IconCopy, IconHistory, IconPin, IconRestore, IconShare, IconTrash } from '../icons';
import {
  AxisVelocityTracker,
  prefersReducedMotion,
  projectMomentum,
  rubberband,
  usePresence,
} from '../motion/physics';
import { useBackHandler } from '../motion/backStack';
import type { DiffLineDto, RichDocumentDto, StudioPrefs, VersionDto } from '../types';
import { AppearanceControls } from './AppearanceControls';
import { SegmentedControl } from './SegmentedControl';

export interface InspectorPanelProps {
  open: boolean;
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
  open,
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
  const { mounted, stage } = usePresence(open, 250);
  const [tab, setTab] = useState<InspectorTab>(doc ? 'outline' : 'style');
  const [versions, setVersions] = useState<VersionDto[]>([]);
  const [selectedVer, setSelectedVer] = useState<string | null>(null);
  const [diffLines, setDiffLines] = useState<DiffLineDto[]>([]);
  const [snapLabel, setSnapLabel] = useState('');
  const [loadingVer, setLoadingVer] = useState(false);
  const [restoreBusy, setRestoreBusy] = useState(false);
  const diffSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const latestDocIdRef = useRef<string | null>(doc?.id ?? null);
  latestDocIdRef.current = doc?.id ?? null;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const asideRef = useRef<HTMLElement | null>(null);
  const scrimRef = useRef<HTMLDivElement | null>(null);
  const velocityRef = useRef(new AxisVelocityTracker());
  const dragRef = useRef<{
    active: boolean;
    pointerId: number;
    startX: number;
    dx: number;
    width: number;
  }>({ active: false, pointerId: -1, startX: 0, dx: 0, width: 320 });

  useEffect(() => {
    diffSeqRef.current += 1;
    setSelectedVer(null);
    setDiffLines([]);
  }, [doc?.id]);

  useEffect(() => {
    if (!doc && tab !== 'style') {
      setTab('style');
    }
  }, [doc, tab]);

  useEffect(() => {
    if (!open || !doc || tab !== 'history') return;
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
  }, [open, doc?.id, tab]);

  useBackHandler(open, onClose);

  const tabOptions = useMemo(() => {
    const list: { value: InspectorTab; label: string }[] = [];
    if (doc) {
      list.push({ value: 'outline', label: dict.outline });
      list.push({ value: 'history', label: dict.history });
      list.push({ value: 'info', label: dict.info });
    }
    list.push({ value: 'style', label: dict.style });
    return list;
  }, [doc, dict.outline, dict.history, dict.info, dict.style]);

  if (!mounted) return null;

  const isDrawerOverlay = typeof window !== 'undefined' && window.innerWidth <= 1024;

  const handleHeaderPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!isDrawerOverlay || (e.target as HTMLElement)?.closest('button')) return;
    const aside = asideRef.current;
    if (!aside) return;
    const rect = aside.getBoundingClientRect();
    dragRef.current = {
      active: true,
      pointerId: e.pointerId,
      startX: e.clientX,
      dx: 0,
      width: Math.max(240, rect.width),
    };
    velocityRef.current.reset(e.clientX);
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic pointer events in tests
    }
    aside.style.transition = 'none';
    aside.style.willChange = 'transform';
    if (scrimRef.current) scrimRef.current.style.transition = 'none';
  };

  const handleHeaderPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d.active || e.pointerId !== d.pointerId || !asideRef.current) return;
    const rawDx = e.clientX - d.startX;
    velocityRef.current.push(e.clientX);
    const dx = rawDx < 0 ? -rubberband(-rawDx, d.width, 0.35) : rawDx;
    d.dx = dx;
    asideRef.current.style.transform = `translate3d(${dx}px, 0, 0)`;
    if (scrimRef.current) {
      const progress = Math.max(0, Math.min(1, dx / d.width));
      scrimRef.current.style.opacity = String(1 - progress * 0.85);
    }
  };

  const handleHeaderPointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d.active || e.pointerId !== d.pointerId) return;
    d.active = false;
    const aside = asideRef.current;
    if (!aside) return;
    const vel = velocityRef.current.velocity();
    const projected = d.dx + projectMomentum(vel, 0.99);
    const shouldClose = d.dx > 20 && (vel > 500 || d.dx > d.width * 0.35 || projected > d.width * 0.48);
    aside.style.transition = '';
    aside.style.willChange = '';
    if (scrimRef.current) scrimRef.current.style.transition = '';
    if (shouldClose) {
      aside.style.transform = '';
      if (scrimRef.current) scrimRef.current.style.opacity = '';
      onClose();
    } else {
      aside.style.transform = '';
      if (scrimRef.current) scrimRef.current.style.opacity = '';
    }
  };

  const handleViewDiff = async (name: string) => {
    if (!doc) return;
    const targetDocId = doc.id;
    const seq = ++diffSeqRef.current;
    if (selectedVer === name) {
      setSelectedVer(null);
      setDiffLines([]);
      return;
    }
    setSelectedVer(name);
    setDiffLines([]);
    try {
      const lines = await api.getVersionDiff(targetDocId, name);
      if (!mountedRef.current || latestDocIdRef.current !== targetDocId || diffSeqRef.current !== seq) {
        return;
      }
      setDiffLines(lines);
    } catch (e) {
      if (!mountedRef.current || latestDocIdRef.current !== targetDocId || diffSeqRef.current !== seq) {
        return;
      }
      setDiffLines([]);
      onToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleSaveSnapshot = async () => {
    if (!doc || restoreBusy) return;
    const targetDocId = doc.id;
    try {
      await onFlushBeforeExport?.();
      const list = await api.saveVersionNow(targetDocId, snapLabel.trim() || null);
      if (!mountedRef.current || latestDocIdRef.current !== targetDocId) return;
      setVersions(list);
      setSnapLabel('');
      onToast(dict.snapshotSavedToast);
    } catch (e) {
      if (mountedRef.current) onToast(e instanceof Error ? e.message : String(e));
    }
  };

  const handleRestore = async (name: string) => {
    if (!doc || restoreBusy || doc.readOnly) return;
    const targetDocId = doc.id;
    setRestoreBusy(true);
    try {
      const restored = await api.restoreVersion(targetDocId, name);
      if (!mountedRef.current || latestDocIdRef.current !== targetDocId) return;
      onDocRestored(restored);
      onToast(dict.restoredToast);
      const list = await api.listVersions(targetDocId);
      if (!mountedRef.current || latestDocIdRef.current !== targetDocId) return;
      setVersions(list);
      setSelectedVer(null);
      setDiffLines([]);
    } catch (e) {
      if (mountedRef.current) onToast(e instanceof Error ? e.message : String(e));
    } finally {
      if (mountedRef.current) setRestoreBusy(false);
    }
  };

  return (
    <>
      <div
        ref={scrimRef}
        className={`inspector-backdrop stage-${stage}`}
        onClick={onClose}
        aria-hidden="true"
      />
      <aside
        ref={asideRef}
        className={`studio-inspector stage-${stage}`}
        aria-label="Document inspector"
      >
        <div
          className="inspector-head"
          onPointerDown={handleHeaderPointerDown}
          onPointerMove={handleHeaderPointerMove}
          onPointerUp={handleHeaderPointerUp}
          onPointerCancel={handleHeaderPointerUp}
        >
          <span className="inspector-head-title">{dict.inspectorTitle}</span>
          <button
            type="button"
            className="icon-btn"
            style={{ width: 32, height: 32 }}
            aria-label={dict.cancel}
            onClick={onClose}
          >
            <IconClose size={16} />
          </button>
        </div>

        <div className="inspector-tabs-wrap">
          <SegmentedControl
            options={tabOptions}
            value={tab}
            onChange={setTab}
            fullWidth
            size="sm"
            ariaLabel={dict.inspectorTitle}
          />
        </div>

        <div className="inspector-body" key={tab}>
          {tab === 'outline' && (
            <>
              {!doc || doc.outline.length === 0 ? (
                <div className="inspector-empty">{dict.noHeadings}</div>
              ) : (
                doc.outline.map((item) => (
                  <button
                    key={item.blockId}
                    type="button"
                    className="outline-btn"
                    style={{
                      paddingLeft: 10 + (item.level - 1) * 14,
                      fontWeight: item.level === 1 ? 650 : 500,
                    }}
                    onClick={() => {
                      const el = document.getElementById(`block-${item.blockId}`);
                      el?.scrollIntoView({
                        behavior: prefersReducedMotion() ? 'auto' : 'smooth',
                        block: 'center',
                      });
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
                <button
                  type="button"
                  className="pill-btn primary"
                  style={{ width: '100%' }}
                  onClick={() => void handleSaveSnapshot()}
                >
                  <IconHistory size={15} /> {dict.saveSnapshot}
                </button>
              </div>

              {loadingVer ? (
                <div className="inspector-empty">Loading…</div>
              ) : versions.length === 0 ? (
                <div className="inspector-empty">{dict.noVersions}</div>
              ) : (
                versions.map((v) => (
                  <div key={v.name} className="version-card">
                    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 6 }}>
                      <strong style={{ fontSize: 13 }}>{v.label || formatTime(v.ms)}</strong>
                      <span style={{ fontSize: 11.5, color: 'var(--ink-muted)', fontVariantNumeric: 'tabular-nums' }}>
                        {Math.max(1, Math.round(v.size / 1024))} KB
                      </span>
                    </div>
                    {v.label && (
                      <div style={{ fontSize: 11.5, color: 'var(--ink-muted)', fontVariantNumeric: 'tabular-nums' }}>
                        {formatTime(v.ms)}
                      </div>
                    )}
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
                        disabled={restoreBusy || doc.readOnly}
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
              <div className="settings-card" style={{ padding: 13, gap: 9 }}>
                <div className="settings-row" style={{ fontSize: 13 }}>
                  <span style={{ color: 'var(--ink-muted)' }}>{dict.wordsUnit}</span>
                  <strong style={{ fontVariantNumeric: 'tabular-nums' }}>
                    {doc.wordCount} · {doc.charCount}
                  </strong>
                </div>
                <div className="settings-row" style={{ fontSize: 13 }}>
                  <span style={{ color: 'var(--ink-muted)' }}>Updated</span>
                  <span style={{ fontVariantNumeric: 'tabular-nums', fontSize: 12.5 }}>
                    {formatTime(doc.modified)}
                  </span>
                </div>
                <div style={{ display: 'flex', flexDirection: 'column', gap: 6, marginTop: 4 }}>
                  <button
                    type="button"
                    className="pill-btn subtle"
                    style={{ width: '100%', justifyContent: 'flex-start' }}
                    onClick={onTogglePin}
                  >
                    <IconPin size={15} /> {doc.pinned ? dict.unpin : dict.pin}
                  </button>
                  <button
                    type="button"
                    className="pill-btn subtle"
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
                    className="pill-btn subtle"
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
                    className="pill-btn danger"
                    style={{ width: '100%', justifyContent: 'flex-start' }}
                    onClick={onTrashCurrent}
                  >
                    <IconTrash size={15} /> {dict.moveToTrash}
                  </button>
                </div>
              </div>

              <div className="settings-card" style={{ padding: 13, gap: 8 }}>
                <div className="settings-card-title">{dict.backlinks}</div>
                {doc.backlinks.length === 0 ? (
                  <div style={{ fontSize: 12.5, color: 'var(--ink-muted)' }}>{dict.noBacklinks}</div>
                ) : (
                  doc.backlinks.map((bl) => (
                    <button
                      key={bl.id}
                      type="button"
                      className="outline-btn"
                      onClick={() => onOpenDoc(bl.id)}
                    >
                      <div style={{ fontWeight: 600, color: 'var(--ink-primary)' }}>
                        {bl.icon ? `${bl.icon} ` : ''}
                        {bl.title}
                      </div>
                      {bl.snippet && (
                        <div style={{ fontSize: 11.5, color: 'var(--ink-muted)', marginTop: 2 }}>
                          {bl.snippet}
                        </div>
                      )}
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
    </>
  );
};
