import React, { useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../bridge';
import { DB_PILL_PALETTE } from '../covers';
import type { Dict } from '../i18n';
import { IconCheck, IconGrid, IconKanban, IconList, IconPlus, IconSearch, IconStar, IconTrash } from '../icons';
import type { DatabaseDto, DbFieldDto, DbRecordDto } from '../types';
import { SegmentedControl } from './SegmentedControl';
import { ModalShell } from './StudioModals';

export interface DatabaseStudioProps {
  db: DatabaseDto;
  dict: Dict;
  isDark: boolean;
  haptics: boolean;
  onDbUpdated: (next: DatabaseDto) => void;
  onToast: (msg: string) => void;
}

type DbMode = 'grid' | 'kanban' | 'gallery';

export const DatabaseStudio: React.FC<DatabaseStudioProps> = ({
  db,
  dict,
  isDark,
  haptics,
  onDbUpdated,
  onToast,
}) => {
  const [tableIdx, setTableIdx] = useState(0);
  const [viewMode, setViewMode] = useState<DbMode>('grid');
  const [filterText, setFilterText] = useState('');
  const [editingRecord, setEditingRecord] = useState<DbRecordDto | null>(null);
  const [showAddField, setShowAddField] = useState(false);
  const [newFieldName, setNewFieldName] = useState('');
  const [newFieldType, setNewFieldType] = useState('text');
  const [newFieldOptions, setNewFieldOptions] = useState('');
  const [busy, setBusy] = useState(false);
  const [progressDraft, setProgressDraft] = useState<Record<string, number>>({});
  const latestDbIdRef = useRef(db.id);
  const mountedRef = useRef(true);
  const inflightCountRef = useRef(0);
  const mutQueueRef = useRef<Promise<void>>(Promise.resolve());
  const editingRecordIdRef = useRef<string | null>(null);
  const activeTableIdRef = useRef<string | null>(null);
  latestDbIdRef.current = db.id;
  editingRecordIdRef.current = editingRecord?.id ?? null;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    setTableIdx(0);
    setFilterText('');
    setEditingRecord(null);
    setShowAddField(false);
    setProgressDraft({});
  }, [db.id]);

  const table = db.tables[Math.min(tableIdx, Math.max(0, db.tables.length - 1))];
  activeTableIdRef.current = table?.id ?? null;

  const stackField = useMemo(() => {
    if (!table) return null;
    const kanbanView = table.views.find((v) => v.kind === 'kanban' && v.stackFieldId);
    if (kanbanView?.stackFieldId) {
      const f = table.fields.find((x) => x.id === kanbanView.stackFieldId);
      if (f) return f;
    }
    return table.fields.find((f) => f.ty === 'single_select') || null;
  }, [table]);

  const filteredRecords = useMemo(() => {
    if (!table) return [];
    const q = filterText.trim().toLowerCase();
    if (!q) return table.records;
    return table.records.filter((r) =>
      Object.values(r.cells).some((c) => c.display.toLowerCase().includes(q))
    );
  }, [table, filterText]);

  const runMutation = (mutation: Record<string, unknown>): Promise<void> => {
    if (db.locked) return Promise.resolve();
    const targetId = db.id;
    const exec = async () => {
      if (!mountedRef.current || latestDbIdRef.current !== targetId) return;
      inflightCountRef.current += 1;
      setBusy(true);
      try {
        const updated = await api.mutateDatabase(targetId, mutation);
        if (!mountedRef.current || latestDbIdRef.current !== targetId) return;
        onDbUpdated(updated);
        const openRecId = editingRecordIdRef.current;
        const activeTblId = activeTableIdRef.current;
        if (openRecId && activeTblId) {
          const nextTable = updated.tables.find((t) => t.id === activeTblId);
          const refreshed = nextTable?.records.find((r) => r.id === openRecId) || null;
          setEditingRecord(refreshed);
        }
        if (haptics) void api.haptic('tick');
      } catch (e) {
        if (mountedRef.current) onToast(e instanceof Error ? e.message : String(e));
      } finally {
        inflightCountRef.current = Math.max(0, inflightCountRef.current - 1);
        if (mountedRef.current && inflightCountRef.current === 0) setBusy(false);
      }
    };
    const next = mutQueueRef.current.then(exec, exec);
    mutQueueRef.current = next;
    return next;
  };

  const closeRecordModal = () => {
    (document.activeElement as HTMLElement | null)?.blur?.();
    editingRecordIdRef.current = null;
    setEditingRecord(null);
  };

  if (!table) {
    return (
      <div className="db-shell">
        <div className="empty-atelier">
          <h3>Empty Database</h3>
        </div>
      </div>
    );
  }

  const primaryField = table.fields[0];

  const pillStyle = (colorIdx: number) => {
    const p = DB_PILL_PALETTE[colorIdx % DB_PILL_PALETTE.length];
    return {
      background: isDark ? p.darkBg : p.bg,
      color: isDark ? p.darkFg : p.fg,
    };
  };

  const renderCellDisplay = (rec: DbRecordDto, f: DbFieldDto, compact = false) => {
    const cell = rec.cells[f.id];
    if (!cell || cell.kind === 'empty') {
      if (f.ty === 'checkbox') {
        return (
          <button
            type="button"
            className="block-todo-box"
            style={{ width: 18, height: 18 }}
            role="checkbox"
            aria-checked={false}
            aria-label={f.name}
            disabled={db.locked}
            onClick={(e) => {
              e.stopPropagation();
              if (db.locked) return;
              void runMutation({
                op: 'updateCell',
                tableId: table.id,
                recordId: rec.id,
                fieldId: f.id,
                value: true,
              });
            }}
          />
        );
      }
      return <span style={{ color: 'var(--ink-muted)', opacity: 0.45 }}>—</span>;
    }

    if (f.ty === 'checkbox') {
      const checked = !!cell.boolVal;
      return (
        <button
          type="button"
          className={`block-todo-box ${checked ? 'checked' : ''}`}
          style={{ width: 18, height: 18 }}
          role="checkbox"
          aria-checked={checked}
          aria-label={f.name}
          disabled={db.locked}
          onClick={(e) => {
            e.stopPropagation();
            if (db.locked) return;
            void runMutation({
              op: 'updateCell',
              tableId: table.id,
              recordId: rec.id,
              fieldId: f.id,
              value: !checked,
            });
          }}
        >
          {checked && <IconCheck size={12} strokeWidth={2.8} />}
        </button>
      );
    }

    if (f.ty === 'single_select' || f.ty === 'multi_select' || f.ty === 'person') {
      const ids = cell.selectIds || [];
      return (
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 4 }}>
          {ids.map((oid) => {
            const opt = f.options.find((o) => o.id === oid);
            if (!opt) return null;
            return (
              <span key={oid} className="db-pill" style={pillStyle(opt.color)}>
                {opt.name}
              </span>
            );
          })}
        </div>
      );
    }

    if (f.ty === 'progress') {
      const pct = Math.max(0, Math.min(100, Math.round((cell.number || 0) * 100)));
      return (
        <div style={{ display: 'inline-flex', alignItems: 'center', whiteSpace: 'nowrap' }}>
          <span className="db-progress-bar" style={compact ? { width: 52 } : undefined}>
            <span className="db-progress-fill" style={{ transform: `scaleX(${pct / 100})` }} />
          </span>
          <span style={{ fontSize: 12, color: 'var(--ink-secondary)', fontVariantNumeric: 'tabular-nums' }}>
            {pct}%
          </span>
        </div>
      );
    }

    if (f.ty === 'rating') {
      const val = Math.round(cell.number || 0);
      const max = f.maxStars || 5;
      return (
        <span className="db-stars" aria-label={`${val} of ${max}`}>
          {Array.from({ length: max }, (_, idx) => {
            const on = idx < val;
            return (
              <IconStar
                key={idx}
                size={13.5}
                filled={on}
                className={on ? 'db-star-on' : 'db-star-off'}
              />
            );
          })}
        </span>
      );
    }

    if (f.ty === 'url' && cell.display) {
      return (
        <button
          type="button"
          style={{ color: 'var(--accent)', textDecoration: 'underline', fontSize: 13, maxWidth: 180, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
          onClick={(e) => {
            e.stopPropagation();
            void api.openExternalUrl(cell.display).catch((err) => {
              onToast(err instanceof Error ? err.message : String(err));
            });
          }}
        >
          {cell.display}
        </button>
      );
    }

    return (
      <span
        style={{
          color: f.computed ? 'var(--ink-secondary)' : 'var(--ink-primary)',
          display: 'block',
          overflow: 'hidden',
          textOverflow: 'ellipsis',
          whiteSpace: 'nowrap',
        }}
      >
        {cell.display}
      </span>
    );
  };

  return (
    <div className="db-shell">
      <div className="db-header-card">
        <div className="db-tabs-row">
          {db.tables.map((t, idx) => (
            <button
              key={t.id}
              type="button"
              className={`pill-btn ${idx === tableIdx ? 'primary' : 'subtle'}`}
              style={{ height: 34, fontSize: 13 }}
              onClick={() => setTableIdx(idx)}
            >
              {t.name}
              <span style={{ opacity: 0.72, fontSize: 11.5 }}>{t.records.length}</span>
            </button>
          ))}
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
          <label className="db-search-box">
            <IconSearch size={14} className="db-search-icon" />
            <input
              className="db-search-input"
              value={filterText}
              onChange={(e) => setFilterText(e.target.value)}
              placeholder={dict.dbSearchPlaceholder}
            />
          </label>

          <SegmentedControl<DbMode>
            value={viewMode}
            onChange={setViewMode}
            size="sm"
            ariaLabel="Database view"
            options={[
              {
                value: 'grid',
                label: (
                  <>
                    <IconList size={14} /> {dict.dbGrid}
                  </>
                ),
              },
              {
                value: 'kanban',
                label: (
                  <>
                    <IconKanban size={14} /> {dict.dbKanban}
                  </>
                ),
              },
              {
                value: 'gallery',
                label: (
                  <>
                    <IconGrid size={14} /> {dict.dbGallery}
                  </>
                ),
              },
            ]}
          />

          <button
            type="button"
            className="pill-btn subtle"
            style={{ height: 34, fontSize: 12.5 }}
            disabled={db.locked}
            onClick={() => setShowAddField(true)}
          >
            + {dict.dbAddColumn}
          </button>

          <button
            type="button"
            className="pill-btn primary"
            style={{ height: 34, fontSize: 12.5 }}
            disabled={busy || db.locked}
            onClick={() => {
              const cells: Record<string, unknown> = {};
              if (primaryField) cells[primaryField.id] = `${dict.dbAddRecord} ${table.records.length + 1}`;
              void runMutation({ op: 'addRecord', tableId: table.id, cells });
            }}
          >
            <IconPlus size={14} /> {dict.dbAddRecord}
          </button>
        </div>
      </div>

      {/* GRID VIEW */}
      {viewMode === 'grid' && (
        <div className="db-grid-card">
          <table className="db-table">
            <thead>
              <tr>
                {table.fields.map((f, idx) => (
                  <th key={f.id} className={idx === 0 ? 'sticky-col' : undefined}>
                    {f.name}
                    {f.computed && (
                      <span style={{ marginLeft: 5, fontSize: 10, opacity: 0.6 }}>fx</span>
                    )}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {filteredRecords.map((rec) => (
                <tr key={rec.id} onClick={() => setEditingRecord(rec)} style={{ cursor: 'pointer' }}>
                  {table.fields.map((f, idx) => (
                    <td key={f.id} className={idx === 0 ? 'sticky-col' : undefined}>
                      {renderCellDisplay(rec, f)}
                    </td>
                  ))}
                </tr>
              ))}
              {!db.locked && (
                <tr className="db-add-row">
                  <td colSpan={table.fields.length} className="db-add-row-cell">
                    <button
                      type="button"
                      className="db-add-row-btn"
                      disabled={busy}
                      onClick={() => {
                        const cells: Record<string, unknown> = {};
                        if (primaryField) cells[primaryField.id] = `${dict.dbAddRecord} ${table.records.length + 1}`;
                        void runMutation({ op: 'addRecord', tableId: table.id, cells });
                      }}
                    >
                      <IconPlus size={14} /> {dict.dbAddRecord}
                    </button>
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      )}

      {/* KANBAN VIEW */}
      {viewMode === 'kanban' && (
        <div className="kanban-board">
          {stackField ? (
            [...stackField.options, { id: '__none__', name: 'Uncategorized', color: 9 }].map((opt) => {
              const laneRecords = filteredRecords.filter((r) => {
                const sel = r.cells[stackField.id]?.selectIds || [];
                if (opt.id === '__none__') return sel.length === 0;
                return sel.includes(opt.id);
              });
              if (opt.id === '__none__' && laneRecords.length === 0) return null;
              return (
                <div key={opt.id} className="kanban-lane">
                  <div className="kanban-lane-head">
                    <span className="db-pill" style={pillStyle(opt.color)}>
                      {opt.name}
                    </span>
                    <span style={{ fontSize: 12, fontWeight: 650, color: 'var(--ink-muted)' }}>
                      {laneRecords.length}
                    </span>
                  </div>
                  <div className="kanban-lane-body">
                    {laneRecords.map((rec) => {
                      const cardTitle = primaryField ? rec.cells[primaryField.id]?.display || `#${rec.auto}` : `#${rec.auto}`;
                      const progressField = table.fields.find((f) => f.ty === 'progress');
                      const personField = table.fields.find((f) => f.ty === 'person' || f.ty === 'multi_select');
                      return (
                        <div
                          key={rec.id}
                          className="kanban-card"
                          role="button"
                          tabIndex={0}
                          onClick={() => setEditingRecord(rec)}
                          onKeyDown={(e) => {
                            if (e.target !== e.currentTarget) return;
                            if (e.key === 'Enter' || e.key === ' ') {
                              e.preventDefault();
                              setEditingRecord(rec);
                            }
                          }}
                        >
                          <div style={{ fontWeight: 650, fontSize: 14, color: 'var(--ink-primary)' }}>{cardTitle}</div>
                          {progressField && renderCellDisplay(rec, progressField, true)}
                          {personField && renderCellDisplay(rec, personField, true)}
                          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 6, marginTop: 2 }}>
                            <select
                              className="code-lang-select"
                              aria-label={`${cardTitle} — ${stackField.name}`}
                              style={{
                                background: 'var(--bg-surface-alt)',
                                borderRadius: 7,
                                padding: '4px 8px',
                                fontSize: 11.5,
                              }}
                              value={opt.id === '__none__' ? '' : opt.id}
                              disabled={db.locked}
                              onClick={(e) => e.stopPropagation()}
                              onChange={(e) => {
                                e.stopPropagation();
                                if (!e.target.value) return;
                                void runMutation({
                                  op: 'moveKanbanCard',
                                  tableId: table.id,
                                  stackFieldId: stackField.id,
                                  recordId: rec.id,
                                  targetOptionId: e.target.value || null,
                                });
                              }}
                            >
                              {opt.id === '__none__' && (
                                <option value="" disabled>
                                  → …
                                </option>
                              )}
                              {stackField.options.map((target) => (
                                <option key={target.id} value={target.id}>
                                  → {target.name}
                                </option>
                              ))}
                            </select>
                          </div>
                        </div>
                      );
                    })}
                    {opt.id !== '__none__' && !db.locked && (
                      <button
                        type="button"
                        className="pill-btn subtle"
                        style={{ width: '100%', height: 34, fontSize: 12.5 }}
                        disabled={busy || db.locked}
                        onClick={() => {
                          const cells: Record<string, unknown> = { [stackField.id]: opt.id };
                          if (primaryField) cells[primaryField.id] = `${opt.name} #${table.records.length + 1}`;
                          void runMutation({ op: 'addRecord', tableId: table.id, cells });
                        }}
                      >
                        <IconPlus size={13} /> {dict.dbAddRecord}
                      </button>
                    )}
                  </div>
                </div>
              );
            })
          ) : (
            <div className="empty-atelier" style={{ width: '100%' }}>
              <h3>Add a Single Select field to enable Kanban</h3>
            </div>
          )}
        </div>
      )}

      {/* GALLERY CARDS VIEW */}
      {viewMode === 'gallery' && (
        <div className="db-cards-grid">
          {filteredRecords.map((rec) => {
            const cardTitle = primaryField ? rec.cells[primaryField.id]?.display || `#${rec.auto}` : `#${rec.auto}`;
            return (
              <div
                key={rec.id}
                className="folio-card"
                role="button"
                tabIndex={0}
                style={{ padding: 15, gap: 10, cursor: 'pointer' }}
                onClick={() => setEditingRecord(rec)}
                onKeyDown={(e) => {
                  if (e.target !== e.currentTarget) return;
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    setEditingRecord(rec);
                  }
                }}
              >
                <div style={{ fontSize: 15.5, fontWeight: 700, color: 'var(--ink-primary)' }}>{cardTitle}</div>
                {table.fields.slice(1, 6).map((f) => (
                  <div key={f.id} style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8, fontSize: 12.5 }}>
                    <span style={{ color: 'var(--ink-muted)', flexShrink: 0 }}>{f.name}</span>
                    <div style={{ minWidth: 0, textAlign: 'right' }}>{renderCellDisplay(rec, f, true)}</div>
                  </div>
                ))}
              </div>
            );
          })}
        </div>
      )}

      {/* RECORD DETAIL EDITOR MODAL */}
      {editingRecord && (
        <ModalShell
          portal
          title={`${dict.dbRecordDetail} #${editingRecord.auto}`}
          bodyStyle={{ display: 'flex', flexDirection: 'column', gap: 14 }}
          onClose={closeRecordModal}
          headerActions={
            !db.locked ? (
              <button
                type="button"
                className="pill-btn danger"
                style={{ height: 32, fontSize: 12.5 }}
                onClick={() => {
                  const rid = editingRecord.id;
                  editingRecordIdRef.current = null;
                  setEditingRecord(null);
                  void runMutation({ op: 'deleteRecord', tableId: table.id, recordId: rid });
                }}
              >
                <IconTrash size={14} /> {dict.dbDeleteRecord}
              </button>
            ) : undefined
          }
        >
                {table.fields.map((f) => {
                  const cell = editingRecord.cells[f.id];
                  return (
                    <div key={f.id} style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                      <label style={{ fontSize: 12.5, fontWeight: 650, color: 'var(--ink-secondary)' }}>
                        {f.name} {f.computed ? '(Computed)' : ''}
                      </label>
                      {f.computed ? (
                        <div style={{ padding: '8px 12px', borderRadius: 10, background: 'var(--bg-surface-alt)', fontSize: 14 }}>
                          {cell?.display || '—'}
                        </div>
                      ) : f.ty === 'checkbox' ? (
                        <button
                          type="button"
                          role="switch"
                          aria-checked={Boolean(cell?.boolVal)}
                          aria-label={f.name}
                          disabled={db.locked}
                          className={`toggle-switch ${cell?.boolVal ? 'on' : ''}`}
                          onClick={() => {
                            if (db.locked) return;
                            void runMutation({
                              op: 'updateCell',
                              tableId: table.id,
                              recordId: editingRecord.id,
                              fieldId: f.id,
                              value: !cell?.boolVal,
                            });
                          }}
                        >
                          <span className="toggle-knob" />
                        </button>
                      ) : f.ty === 'single_select' ? (
                        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                          {f.options.map((opt) => {
                            const active = cell?.selectIds?.includes(opt.id);
                            return (
                              <button
                                key={opt.id}
                                type="button"
                                className="db-pill"
                                disabled={db.locked}
                                style={{
                                  ...pillStyle(opt.color),
                                  padding: '5px 12px',
                                  border: active ? '2px solid var(--ink-primary)' : '2px solid transparent',
                                }}
                                onClick={() => {
                                  if (db.locked) return;
                                  void runMutation({
                                    op: 'updateCell',
                                    tableId: table.id,
                                    recordId: editingRecord.id,
                                    fieldId: f.id,
                                    value: active ? '' : opt.id,
                                  });
                                }}
                              >
                                {opt.name}
                              </button>
                            );
                          })}
                        </div>
                      ) : f.ty === 'multi_select' || f.ty === 'person' ? (
                        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                          {f.options.map((opt) => {
                            const cur = cell?.selectIds || [];
                            const active = cur.includes(opt.id);
                            return (
                              <button
                                key={opt.id}
                                type="button"
                                className="db-pill"
                                disabled={db.locked}
                                style={{
                                  ...pillStyle(opt.color),
                                  padding: '5px 12px',
                                  border: active ? '2px solid var(--ink-primary)' : '2px solid transparent',
                                }}
                                onClick={() => {
                                  if (db.locked) return;
                                  const next = active ? cur.filter((x) => x !== opt.id) : [...cur, opt.id];
                                  void runMutation({
                                    op: 'updateCell',
                                    tableId: table.id,
                                    recordId: editingRecord.id,
                                    fieldId: f.id,
                                    value: next,
                                  });
                                }}
                              >
                                {opt.name}
                              </button>
                            );
                          })}
                        </div>
                      ) : f.ty === 'rating' ? (
                        <div style={{ display: 'flex', gap: 6 }}>
                          {Array.from({ length: f.maxStars || 5 }, (_, i) => i + 1).map((star) => {
                            const on = star <= Math.round(cell?.number || 0);
                            return (
                              <button
                                key={star}
                                type="button"
                                className="icon-btn"
                                style={{ width: 32, height: 32 }}
                                aria-label={`${star} stars`}
                                disabled={db.locked}
                                onClick={() => {
                                  if (db.locked) return;
                                  void runMutation({
                                    op: 'updateCell',
                                    tableId: table.id,
                                    recordId: editingRecord.id,
                                    fieldId: f.id,
                                    value: star,
                                  });
                                }}
                              >
                                <IconStar size={19} filled={on} className={on ? 'db-star-on' : 'db-star-off'} />
                              </button>
                            );
                          })}
                        </div>
                      ) : f.ty === 'progress' ? (() => {
                        const draftKey = `${editingRecord.id}:${f.id}`;
                        const committedPct = Math.round((cell?.number || 0) * 100);
                        const pct = progressDraft[draftKey] ?? committedPct;
                        const commitPct = (nextPct: number) => {
                          setProgressDraft((prev) => {
                            const copy = { ...prev };
                            delete copy[draftKey];
                            return copy;
                          });
                          if (nextPct === committedPct) return;
                          void runMutation({
                            op: 'updateCell',
                            tableId: table.id,
                            recordId: editingRecord.id,
                            fieldId: f.id,
                            value: nextPct / 100,
                          });
                        };
                        return (
                          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
                            <input
                              type="range"
                              min={0}
                              max={100}
                              step={5}
                              disabled={db.locked}
                              value={pct}
                              style={{ flex: 1 }}
                              onChange={(e) => {
                                const next = parseInt(e.target.value, 10);
                                setProgressDraft((prev) => ({ ...prev, [draftKey]: next }));
                              }}
                              onMouseUp={(e) => commitPct(parseInt(e.currentTarget.value, 10))}
                              onTouchEnd={(e) => commitPct(parseInt(e.currentTarget.value, 10))}
                              onKeyUp={(e) => commitPct(parseInt(e.currentTarget.value, 10))}
                              onBlur={(e) => commitPct(parseInt(e.currentTarget.value, 10))}
                            />
                            <span style={{ minWidth: 42, fontWeight: 650 }}>
                              {pct}%
                            </span>
                          </div>
                        );
                      })() : (() => {
                        const initialVal =
                          f.ty === 'number' || f.ty === 'currency'
                            ? cell?.number !== undefined
                              ? String(cell.number)
                              : ''
                            : cell?.display || '';
                        return (
                          <input
                            key={`${editingRecord.id}:${f.id}:${initialVal}`}
                            className="field-input"
                            readOnly={db.locked}
                            defaultValue={initialVal}
                            onBlur={(e) => {
                              if (db.locked) return;
                              const raw = e.target.value;
                              if (raw === initialVal) return;
                              void runMutation({
                                op: 'updateCell',
                                tableId: table.id,
                                recordId: editingRecord.id,
                                fieldId: f.id,
                                value: raw,
                              });
                            }}
                          />
                        );
                      })()}
                    </div>
                  );
                })}
        </ModalShell>
      )}

      {/* ADD FIELD MODAL */}
      {showAddField && (
        <ModalShell
          portal
          title={dict.dbAddColumn}
          bodyStyle={{ display: 'flex', flexDirection: 'column', gap: 14 }}
          onClose={() => setShowAddField(false)}
        >
                <div>
                  <label style={{ fontSize: 12.5, fontWeight: 650, display: 'block', marginBottom: 6 }}>
                    {dict.dbNewColName}
                  </label>
                  <input
                    className="field-input"
                    value={newFieldName}
                    onChange={(e) => setNewFieldName(e.target.value)}
                    placeholder="Status, Owner, Score…"
                    autoFocus
                  />
                </div>
                <div>
                  <label style={{ fontSize: 12.5, fontWeight: 650, display: 'block', marginBottom: 6 }}>
                    {dict.dbFieldType}
                  </label>
                  <select
                    className="field-input"
                    value={newFieldType}
                    onChange={(e) => setNewFieldType(e.target.value)}
                  >
                    <option value="text">Text</option>
                    <option value="single_select">Single Select</option>
                    <option value="multi_select">Multi Select</option>
                    <option value="number">Number</option>
                    <option value="currency">Currency</option>
                    <option value="progress">Progress</option>
                    <option value="rating">Rating</option>
                    <option value="checkbox">Checkbox</option>
                    <option value="date">Date</option>
                    <option value="url">URL</option>
                  </select>
                </div>
                {(newFieldType === 'single_select' || newFieldType === 'multi_select') && (
                  <div>
                    <label style={{ fontSize: 12.5, fontWeight: 650, display: 'block', marginBottom: 6 }}>
                      Options (comma-separated)
                    </label>
                    <input
                      className="field-input"
                      value={newFieldOptions}
                      onChange={(e) => setNewFieldOptions(e.target.value)}
                      placeholder="Todo, In Progress, Done"
                    />
                  </div>
                )}
                <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 6 }}>
                  <button type="button" className="pill-btn subtle" onClick={() => setShowAddField(false)}>
                    {dict.cancel}
                  </button>
                  <button
                    type="button"
                    className="pill-btn primary"
                    onClick={() => {
                      const clean = newFieldName.trim();
                      if (!clean) return;
                      const options = newFieldOptions
                        .split(/[,，]/)
                        .map((s) => s.trim())
                        .filter(Boolean);
                      setShowAddField(false);
                      setNewFieldName('');
                      setNewFieldOptions('');
                      void runMutation({
                        op: 'addField',
                        tableId: table.id,
                        name: clean,
                        fieldType: newFieldType,
                        options,
                      });
                    }}
                  >
                    {dict.create}
                  </button>
                </div>
        </ModalShell>
      )}
    </div>
  );
};
