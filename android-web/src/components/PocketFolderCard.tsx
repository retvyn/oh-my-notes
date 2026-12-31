import React, { useMemo } from 'react';
import { IconMore, IconPin } from '../icons';
import type { EntryDto } from '../types';

export interface PocketFolderCardProps {
  entry: EntryDto;
  itemsUnit: string;
  emptyHint: string;
  style?: React.CSSProperties;
  onOpen: () => void;
  onMore: (e: React.MouseEvent) => void;
}

/** Deterministic PRNG for realistic miniature paper sketch lines (mirrors desktop FolderCards). */
function seededWidths(seedStr: string): number[] {
  let h = 2166136261;
  for (let i = 0; i < seedStr.length; i++) {
    h ^= seedStr.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  const next = () => {
    h ^= h << 13;
    h ^= h >>> 7;
    h ^= h << 17;
    return ((h >>> 0) % 1000) / 1000;
  };
  return [
    Math.round(48 + next() * 26),
    Math.round(74 + next() * 20),
    Math.round(62 + next() * 28),
    Math.round(40 + next() * 32),
  ];
}

export const PocketFolderCard: React.FC<PocketFolderCardProps> = ({
  entry,
  itemsUnit,
  emptyHint,
  style,
  onOpen,
  onMore,
}) => {
  const count = Math.max(0, entry.childCount || 0);
  const paperCount = count === 0 ? 0 : count === 1 ? 1 : count === 2 ? 2 : 3;
  const lines = useMemo(() => seededWidths(entry.id || entry.title), [entry.id, entry.title]);

  return (
    <article className="pocket-folder-card" style={style}>
      {/* Primary clickable surface (keeps Actions button a valid sibling, never nested) */}
      <button
        type="button"
        className="pocket-card-hit"
        aria-label={`${entry.title}, ${count} ${itemsUnit}`}
        onClick={onOpen}
      />

      {/* Non-stretching sculpted folder backplate: fixed-ratio S-curve ear + pixel-matched body */}
      <div className="pocket-back-shell" aria-hidden="true">
        <svg className="pocket-tab-svg" viewBox="0 0 118 16" preserveAspectRatio="none">
          <path
            d="M 0 16 L 0 12 Q 0 0 12 0 L 74 0 C 88 0 94 14 110 14 L 118 14 L 118 16 Z"
            fill="var(--pocket-back-top)"
          />
        </svg>
        <div className="pocket-back-body" />
      </div>

      {/* Stacked miniature document sheets peeking out of the translucent pocket */}
      <div className="pocket-papers-stage" aria-hidden="true">
        {paperCount >= 3 && <div className="pocket-sheet pocket-sheet-3" />}
        {paperCount >= 2 && <div className="pocket-sheet pocket-sheet-2" />}
        {paperCount >= 1 ? (
          <div className="pocket-sheet pocket-sheet-1">
            <span
              className="pocket-sheet-accent"
              style={{ width: `${Math.min(46, Math.round(lines[0] * 0.6))}%` }}
            />
            {entry.snippet ? (
              <>
                <div className="pocket-sheet-excerpt">{entry.snippet}</div>
                <div className="pocket-sheet-lines pocket-sheet-lines-subtle">
                  <span className="pocket-line" style={{ width: `${lines[1]}%` }} />
                  <span className="pocket-line" style={{ width: `${lines[3]}%` }} />
                </div>
              </>
            ) : (
              <div className="pocket-sheet-lines">
                <span className="pocket-line pocket-line-head" style={{ width: `${lines[0]}%` }} />
                <span className="pocket-line" style={{ width: `${lines[1]}%` }} />
                <span className="pocket-line" style={{ width: `${lines[2]}%` }} />
                <span className="pocket-line" style={{ width: `${lines[3]}%` }} />
              </div>
            )}
          </div>
        ) : (
          <div className="pocket-empty-cue">{emptyHint}</div>
        )}
      </div>

      {/* Translucent frosted glass front pocket lip — flush corners & specular top highlight */}
      <div className="pocket-front-lip">
        <div className="pocket-front-top">
          <div className="pocket-title">{entry.title}</div>
          <button
            type="button"
            className="icon-btn pocket-more-btn"
            aria-label={`${entry.title} actions`}
            onClick={onMore}
          >
            <IconMore size={15} />
          </button>
        </div>
        <div className="pocket-meta">
          <span className="pocket-meta-count">
            {count} {itemsUnit}
            {entry.pinned && (
              <span className="folio-pin-dot" aria-label="Pinned">
                <IconPin size={11} />
              </span>
            )}
          </span>
        </div>
      </div>
    </article>
  );
};
