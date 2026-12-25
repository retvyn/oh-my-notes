import React, { useEffect, useState } from 'react';
import { createPortal } from 'react-dom';
import { api } from '../bridge';
import type { Dict } from '../i18n';
import {
  IconBoard,
  IconClose,
  IconDatabase,
  IconDoc,
  IconFolder,
  IconPin,
  IconSearch,
  IconTrash,
} from '../icons';
import type { EntryDto, SearchHitDto } from '../types';

export interface ModalShellProps {
  title?: React.ReactNode;
  onClose: () => void;
  variant?: 'modal' | 'sheet';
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

export const ModalShell: React.FC<ModalShellProps> = ({
  title,
  onClose,
  variant = 'modal',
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
  const closeBtn = !hideClose ? (
    <button type="button" className="icon-btn" onClick={onClose}>
      <IconClose size={closeSize} />
    </button>
  ) : null;

  const content = (
    <div className={isSheet ? 'sheet-overlay' : 'modal-overlay'} onClick={onClose}>
      <div
        className={isSheet ? 'sheet-panel' : `modal-panel${wide ? ' wide' : ''}`}
        style={panelStyle}
        onClick={(e) => e.stopPropagation()}
      >
        {isSheet && <div className="sheet-handle" />}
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
        <div className="modal-body" style={bodyStyle}>
          {children}
        </div>
      </div>
    </div>
  );

  return portal ? createPortal(content, document.body) : content;
};

export interface SearchModalProps {
  dict: Dict;
  onClose: () => void;
  onSelectHit: (hit: SearchHitDto) => void;
}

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
    }, 160);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [query]);

  return (
    <ModalShell
      onClose={onClose}
      headStyle={{ padding: '12px 16px' }}
      bodyStyle={{ padding: '10px 12px' }}
      headerLeft={
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, flex: 1 }}>
          <IconSearch size={18} />
          <input
            className="field-input"
            style={{ border: 'none', padding: '6px 4px', boxShadow: 'none', background: 'transparent' }}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={dict.searchPlaceholder}
            autoFocus
          />
        </div>
      }
    >
      {!query.trim() ? (
        <div style={{ padding: '24px 14px', textAlign: 'center', color: 'var(--ink-muted)', fontSize: 13.5 }}>
          {dict.searchEmpty}
        </div>
      ) : searching ? (
        <div style={{ padding: '24px 14px', textAlign: 'center', color: 'var(--ink-muted)', fontSize: 13.5 }}>
          …
        </div>
      ) : hits.length === 0 ? (
        <div style={{ padding: '24px 14px', textAlign: 'center', color: 'var(--ink-muted)', fontSize: 13.5 }}>
          {dict.noResults}
        </div>
      ) : (
        hits.map((hit) => (
          <button
            key={hit.id}
            type="button"
            className="list-row"
            style={{ borderRadius: 11, borderBottom: 'none', marginBottom: 4 }}
            onClick={() => {
              onSelectHit(hit);
              onClose();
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
              <div className="list-row-title">{hit.title}</div>
              {hit.snippet && <div className="list-row-sub">{hit.snippet}</div>}
            </div>
            <span className="rail-item-count">{hit.matchCount}</span>
          </button>
        ))
      )}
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

export const EntryActionsSheet: React.FC<EntryActionsSheetProps> = ({
  entry,
  dict,
  onClose,
  onPin,
  onRename,
  onDuplicate,
  onTrash,
}) => (
  <ModalShell
    variant="sheet"
    title={`${entry.icon ? `${entry.icon} ` : ''}${entry.title}`}
    titleStyle={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
    bodyStyle={{ display: 'flex', flexDirection: 'column', gap: 8 }}
    onClose={onClose}
  >
    <button type="button" className="pill-btn" style={{ justifyContent: 'flex-start', height: 44 }} onClick={() => { onClose(); onPin(); }}>
      <IconPin size={16} /> {entry.pinned ? dict.unpin : dict.pin}
    </button>
    <button type="button" className="pill-btn" style={{ justifyContent: 'flex-start', height: 44 }} onClick={() => { onClose(); onRename(); }}>
      ✎ {dict.rename}
    </button>
    {!entry.isFolder && (
      <button type="button" className="pill-btn" style={{ justifyContent: 'flex-start', height: 44 }} onClick={() => { onClose(); onDuplicate(); }}>
        ⧉ {dict.duplicate}
      </button>
    )}
    <button type="button" className="pill-btn danger" style={{ justifyContent: 'flex-start', height: 44 }} onClick={() => { onClose(); onTrash(); }}>
      <IconTrash size={16} /> {dict.moveToTrash}
    </button>
  </ModalShell>
);

export interface PromptModalProps {
  title: string;
  initialValue: string;
  dict: Dict;
  onCancel: () => void;
  onConfirm: (value: string) => void;
}

export const PromptModal: React.FC<PromptModalProps> = ({
  title,
  initialValue,
  dict,
  onCancel,
  onConfirm,
}) => {
  const [val, setVal] = useState(initialValue);
  return (
    <ModalShell
      title={title}
      panelStyle={{ maxWidth: 420 }}
      bodyStyle={{ display: 'flex', flexDirection: 'column', gap: 14 }}
      closeSize={17}
      onClose={onCancel}
    >
      <input
        className="field-input"
        value={val}
        onChange={(e) => setVal(e.target.value)}
        autoFocus
        onKeyDown={(e) => {
          if (e.key === 'Enter') onConfirm(val);
        }}
      />
      <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8 }}>
        <button type="button" className="pill-btn subtle" onClick={onCancel}>{dict.cancel}</button>
        <button type="button" className="pill-btn primary" onClick={() => onConfirm(val)}>{dict.confirm}</button>
      </div>
    </ModalShell>
  );
};
