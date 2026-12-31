import React, { createContext, useCallback, useContext, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { api } from '../bridge';
import type { Dict } from '../i18n';
import {
  IconBoard,
  IconClose,
  IconCopy,
  IconDatabase,
  IconDoc,
  IconEdit,
  IconFolder,
  IconPin,
  IconSearch,
  IconTrash,
} from '../icons';
import {
  AxisVelocityTracker,
  prefersReducedMotion,
  projectMomentum,
  rubberband,
} from '../motion/physics';
import { useBackHandler } from '../motion/backStack';
import type { EntryDto, SearchHitDto } from '../types';

const ModalCloseContext = createContext<(() => void) | null>(null);

export function useModalClose(fallback: () => void): () => void {
  const ctx = useContext(ModalCloseContext);
  return ctx ?? fallback;
}

export interface ModalShellProps {
  title?: React.ReactNode;
  onClose: () => void;
  variant?: 'modal' | 'sheet';
  alignTop?: boolean;
  highPriority?: boolean;
  wide?: boolean;
  portal?: boolean;
  panelStyle?: React.CSSProperties;
  headStyle?: React.CSSProperties;
  titleStyle?: React.CSSProperties;
  bodyStyle?: React.CSSProperties;
  headerLeft?: React.ReactNode;
  headerActions?: React.ReactNode;
  hideClose?: boolean;
  closeSize?: number;
  children: React.ReactNode;
}

/**
 * Physical Modal & Draggable Bottom Sheet shell.
 * Backdrop scrim is a SIBLING of the panel so fading the scrim during enter, drag,
 * bounce-back, or exit NEVER ghosts/fades the sheet surface itself.
 */
export const ModalShell: React.FC<ModalShellProps> = ({
  title,
  onClose,
  variant = 'modal',
  alignTop = false,
  highPriority = false,
  wide,
  portal,
  panelStyle,
  headStyle,
  titleStyle,
  bodyStyle,
  headerLeft,
  headerActions,
  hideClose,
  closeSize = 18,
  children,
}) => {
  const isSheet = variant === 'sheet';
  const [stage, setStage] = useState<'entering' | 'entered' | 'exiting'>('entering');
  const closingRef = useRef(false);
  const closeTimerRef = useRef<number | null>(null);
  const bounceTimerRef = useRef<number | null>(null);
  const backdropRef = useRef<HTMLDivElement | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const bodyRef = useRef<HTMLDivElement | null>(null);
  const velocityRef = useRef(new AxisVelocityTracker());
  const dragRef = useRef<{
    active: boolean;
    pointerId: number;
    startY: number;
    dy: number;
    height: number;
    crossedThreshold: boolean;
  }>({
    active: false,
    pointerId: -1,
    startY: 0,
    dy: 0,
    height: 360,
    crossedThreshold: false,
  });

  useEffect(() => {
    let raf2 = 0;
    const raf1 = window.requestAnimationFrame(() => {
      raf2 = window.requestAnimationFrame(() => {
        setStage('entered');
      });
    });
    return () => {
      window.cancelAnimationFrame(raf1);
      if (raf2) window.cancelAnimationFrame(raf2);
      if (closeTimerRef.current !== null) window.clearTimeout(closeTimerRef.current);
      if (bounceTimerRef.current !== null) window.clearTimeout(bounceTimerRef.current);
    };
  }, []);

  const requestClose = useCallback(
    (customMs?: number) => {
      if (closingRef.current) return;
      closingRef.current = true;
      if (bounceTimerRef.current !== null) {
        window.clearTimeout(bounceTimerRef.current);
        bounceTimerRef.current = null;
      }
      setStage('exiting');
      const dur = prefersReducedMotion() ? 110 : customMs ?? (isSheet ? 220 : 165);
      closeTimerRef.current = window.setTimeout(() => {
        onClose();
      }, dur);
    },
    [isSheet, onClose]
  );

  useBackHandler(true, requestClose);

  const startSheetDrag = (e: React.PointerEvent<HTMLElement>) => {
    if (!isSheet || closingRef.current) return;
    if ((e.target as HTMLElement)?.closest('button, input, textarea, select, a')) return;
    const panel = panelRef.current;
    if (!panel) return;
    const rect = panel.getBoundingClientRect();
    dragRef.current = {
      active: true,
      pointerId: e.pointerId,
      startY: e.clientY,
      dy: 0,
      height: Math.max(200, rect.height),
      crossedThreshold: false,
    };
    velocityRef.current.reset(e.clientY);
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic PointerEvent in tests has no active native pointer capture
    }
    if (bounceTimerRef.current !== null) {
      window.clearTimeout(bounceTimerRef.current);
      bounceTimerRef.current = null;
    }
    panel.style.transition = 'none';
    panel.style.willChange = 'transform';
    if (backdropRef.current) backdropRef.current.style.transition = 'none';
  };

  const moveSheetDrag = (e: React.PointerEvent<HTMLElement>) => {
    const d = dragRef.current;
    if (!d.active || e.pointerId !== d.pointerId || !panelRef.current) return;
    const rawDy = e.clientY - d.startY;
    velocityRef.current.push(e.clientY);
    const dy = rawDy < 0 ? -rubberband(-rawDy, d.height, 0.42) : rawDy;
    d.dy = dy;

    const dismissThreshold = Math.min(148, d.height * 0.36);
    const nowCrossed = dy > dismissThreshold;
    if (nowCrossed && !d.crossedThreshold) {
      d.crossedThreshold = true;
      void api.haptic('tick');
    } else if (!nowCrossed && d.crossedThreshold) {
      d.crossedThreshold = false;
    }

    // Panel stays crisp at opacity: 1 — only transform moves 1:1 with pointer!
    panelRef.current.style.transform = `translate3d(0, ${dy}px, 0)`;
    if (backdropRef.current) {
      const progress = Math.max(0, Math.min(1, dy / d.height));
      backdropRef.current.style.opacity = String(1 - progress * 0.9);
    }
  };

  const endSheetDrag = (e: React.PointerEvent<HTMLElement>) => {
    const d = dragRef.current;
    if (!d.active || e.pointerId !== d.pointerId) return;
    d.active = false;
    const panel = panelRef.current;
    const backdrop = backdropRef.current;
    if (!panel) return;

    const vel = velocityRef.current.velocity();
    const projected = d.dy + projectMomentum(vel, 0.99);
    const dismissThreshold = Math.min(148, d.height * 0.36);
    const shouldDismiss =
      d.dy > 24 && (vel > 540 || d.dy > dismissThreshold || projected > d.height * 0.5);

    if (shouldDismiss) {
      const remaining = Math.max(40, d.height - d.dy);
      const speedPxMs = Math.max(0.85, vel / 1000);
      const finishMs = prefersReducedMotion()
        ? 110
        : Math.max(120, Math.min(220, Math.round(remaining / speedPxMs)));
      panel.style.transition = `transform ${finishMs}ms cubic-bezier(0.32, 0.72, 0, 1)`;
      panel.style.transform = 'translate3d(0, 104%, 0)';
      if (backdrop) {
        backdrop.style.transition = `opacity ${finishMs}ms ease-out`;
        backdrop.style.opacity = '0';
      }
      requestClose(finishMs);
    } else {
      panel.style.transition = 'transform 300ms cubic-bezier(0.22, 1, 0.36, 1)';
      panel.style.transform = '';
      if (backdrop) {
        backdrop.style.transition = 'opacity 240ms ease-out';
        backdrop.style.opacity = '';
      }
      if (bounceTimerRef.current !== null) window.clearTimeout(bounceTimerRef.current);
      bounceTimerRef.current = window.setTimeout(() => {
        bounceTimerRef.current = null;
        if (panelRef.current) {
          panelRef.current.style.transition = '';
          panelRef.current.style.willChange = '';
        }
        if (backdropRef.current) backdropRef.current.style.transition = '';
      }, 310);
    }
  };

  const closeBtn = !hideClose ? (
    <button type="button" className="icon-btn" aria-label="Close" onClick={() => requestClose()}>
      <IconClose size={closeSize} />
    </button>
  ) : null;

  const hostClass = isSheet
    ? `sheet-host${highPriority ? ' high-priority' : ''}`
    : `modal-host${alignTop ? ' align-top' : ''}${highPriority ? ' high-priority' : ''}`;

  const content = (
    <ModalCloseContext.Provider value={() => requestClose()}>
      <div className={hostClass}>
        <div
          ref={backdropRef}
          className={`${isSheet ? 'sheet-backdrop' : 'modal-backdrop'} stage-${stage}`}
          onClick={() => requestClose()}
          aria-hidden="true"
        />
        <div
          ref={panelRef}
          role="dialog"
          aria-modal="true"
          className={`${isSheet ? 'sheet-panel' : `modal-panel${wide ? ' wide' : ''}`} stage-${stage}`}
          style={panelStyle}
          onClick={(e) => e.stopPropagation()}
        >
          {isSheet ? (
            <div
              className="sheet-drag-zone"
              onPointerDown={startSheetDrag}
              onPointerMove={moveSheetDrag}
              onPointerUp={endSheetDrag}
              onPointerCancel={endSheetDrag}
            >
              <div className="sheet-handle" />
              <div className="modal-head sheet-head" style={headStyle}>
                {headerLeft ?? (
                  <h3 className="modal-title" style={titleStyle}>
                    {title}
                  </h3>
                )}
                {headerActions ? (
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                    {headerActions}
                    {closeBtn}
                  </div>
                ) : (
                  closeBtn
                )}
              </div>
            </div>
          ) : (
            <div className="modal-head" style={headStyle}>
              {headerLeft ?? (
                <h3 className="modal-title" style={titleStyle}>
                  {title}
                </h3>
              )}
              {headerActions ? (
                <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                  {headerActions}
                  {closeBtn}
                </div>
              ) : (
                closeBtn
              )}
            </div>
          )}
          <div ref={bodyRef} className={`modal-body${isSheet ? ' sheet-body' : ''}`} style={bodyStyle}>
            {children}
          </div>
        </div>
      </div>
    </ModalCloseContext.Provider>
  );

  return portal ? createPortal(content, document.body) : content;
};

function highlightMatch(text: string, query: string): React.ReactNode {
  const q = query.trim();
  if (!q) return text;
  const idx = text.toLowerCase().indexOf(q.toLowerCase());
  if (idx === -1) return text;
  return (
    <>
      {text.slice(0, idx)}
      <mark className="search-mark">{text.slice(idx, idx + q.length)}</mark>
      {text.slice(idx + q.length)}
    </>
  );
}

export interface SearchModalProps {
  dict: Dict;
  onClose: () => void;
  onSelectHit: (hit: SearchHitDto) => void;
}

const SearchModalResults: React.FC<{
  query: string;
  hits: SearchHitDto[];
  searching: boolean;
  dict: Dict;
  onSelectHit: (hit: SearchHitDto) => void;
  onClose: () => void;
}> = ({ query, hits, searching, dict, onSelectHit, onClose }) => {
  const closeWithMotion = useModalClose(onClose);
  if (!query.trim()) return <div className="modal-empty-copy">{dict.searchEmpty}</div>;
  if (searching) return <div className="modal-empty-copy">…</div>;
  if (hits.length === 0) return <div className="modal-empty-copy">{dict.noResults}</div>;

  return (
    <>
      {hits.map((hit) => (
        <button
          key={hit.id}
          type="button"
          className="list-row search-hit-row"
          onClick={() => {
            onSelectHit(hit);
            closeWithMotion();
          }}
        >
          <div className="list-row-icon">
            {hit.icon ? (
              <span>{hit.icon}</span>
            ) : hit.isFolder ? (
              <IconFolder size={18} />
            ) : hit.kind === 'board' ? (
              <IconBoard size={18} />
            ) : hit.kind === 'table' ? (
              <IconDatabase size={18} />
            ) : (
              <IconDoc size={18} />
            )}
          </div>
          <div className="list-row-body">
            <div className="list-row-title">{highlightMatch(hit.title, query)}</div>
            {hit.snippet && <div className="list-row-sub">{highlightMatch(hit.snippet, query)}</div>}
          </div>
          <span className="rail-item-count" aria-label={`${hit.matchCount} ${dict.matchesCount}`}>
            {hit.matchCount}
          </span>
        </button>
      ))}
    </>
  );
};

export const SearchModal: React.FC<SearchModalProps> = ({ dict, onClose, onSelectHit }) => {
  const [query, setQuery] = useState('');
  const [hits, setHits] = useState<SearchHitDto[]>([]);
  const [searching, setSearching] = useState(false);

  useEffect(() => {
    let alive = true;
    const q = query.trim();
    if (!q) {
      setHits([]);
      setSearching(false);
      return;
    }
    setSearching(true);
    const timer = window.setTimeout(() => {
      api
        .searchDocuments(q)
        .then((res) => {
          if (alive) setHits(res);
        })
        .catch(() => {
          if (alive) setHits([]);
        })
        .finally(() => {
          if (alive) setSearching(false);
        });
    }, 140);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [query]);

  return (
    <ModalShell
      alignTop
      onClose={onClose}
      headStyle={{ padding: '12px 16px' }}
      bodyStyle={{ padding: '10px 12px' }}
      headerLeft={
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, flex: 1 }}>
          <IconSearch size={18} className="search-modal-icon" />
          <input
            className="field-input search-bare-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={dict.searchPlaceholder}
            enterKeyHint="search"
            autoFocus
          />
        </div>
      }
    >
      <SearchModalResults
        query={query}
        hits={hits}
        searching={searching}
        dict={dict}
        onSelectHit={onSelectHit}
        onClose={onClose}
      />
    </ModalShell>
  );
};

export interface EntryActionsSheetProps {
  entry: EntryDto;
  dict: Dict;
  onClose: () => void;
  onPin: () => void;
  onRename: () => void;
  onDuplicate: () => void;
  onTrash: () => void;
}

const EntryActionsBody: React.FC<EntryActionsSheetProps> = ({
  entry,
  dict,
  onClose,
  onPin,
  onRename,
  onDuplicate,
  onTrash,
}) => {
  const closeWithMotion = useModalClose(onClose);
  const runAfterClose = (fn: () => void) => {
    closeWithMotion();
    fn();
  };

  return (
    <>
      <button type="button" className="sheet-action-row" onClick={() => runAfterClose(onPin)}>
        <span className="sheet-action-icon">
          <IconPin size={16} />
        </span>
        <span>{entry.pinned ? dict.unpin : dict.pin}</span>
      </button>
      <button type="button" className="sheet-action-row" onClick={() => runAfterClose(onRename)}>
        <span className="sheet-action-icon">
          <IconEdit size={16} />
        </span>
        <span>{dict.rename}</span>
      </button>
      {!entry.isFolder && (
        <button type="button" className="sheet-action-row" onClick={() => runAfterClose(onDuplicate)}>
          <span className="sheet-action-icon">
            <IconCopy size={16} />
          </span>
          <span>{dict.duplicate}</span>
        </button>
      )}
      <div className="sheet-action-sep" />
      <button type="button" className="sheet-action-row danger" onClick={() => runAfterClose(onTrash)}>
        <span className="sheet-action-icon">
          <IconTrash size={16} />
        </span>
        <span>{dict.moveToTrash}</span>
      </button>
    </>
  );
};

export const EntryActionsSheet: React.FC<EntryActionsSheetProps> = (props) => (
  <ModalShell
    variant="sheet"
    title={`${props.entry.icon ? `${props.entry.icon} ` : ''}${props.entry.title}`}
    titleStyle={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
    bodyStyle={{ display: 'flex', flexDirection: 'column', gap: 4, paddingTop: 10 }}
    onClose={props.onClose}
  >
    <EntryActionsBody {...props} />
  </ModalShell>
);

export interface PromptModalProps {
  title: string;
  initialValue: string;
  dict: Dict;
  onCancel: () => void;
  onConfirm: (value: string) => void;
}

const PromptBody: React.FC<PromptModalProps> = ({ initialValue, dict, onCancel, onConfirm }) => {
  const [val, setVal] = useState(initialValue);
  const closeWithMotion = useModalClose(onCancel);
  return (
    <>
      <input
        className="field-input"
        value={val}
        onChange={(e) => setVal(e.target.value)}
        enterKeyHint="done"
        autoFocus
        onKeyDown={(e) => {
          if (e.key === 'Enter') onConfirm(val);
        }}
      />
      <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8 }}>
        <button type="button" className="pill-btn subtle" onClick={closeWithMotion}>
          {dict.cancel}
        </button>
        <button type="button" className="pill-btn primary" onClick={() => onConfirm(val)}>
          {dict.confirm}
        </button>
      </div>
    </>
  );
};

export const PromptModal: React.FC<PromptModalProps> = (props) => (
  <ModalShell
    highPriority
    title={props.title}
    panelStyle={{ maxWidth: 420 }}
    bodyStyle={{ display: 'flex', flexDirection: 'column', gap: 14 }}
    closeSize={17}
    onClose={props.onCancel}
  >
    <PromptBody {...props} />
  </ModalShell>
);
