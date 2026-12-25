import React from 'react';
import type { Dict } from '../i18n';
import type {
  CanvasTheme,
  DocTheme,
  FontPersonality,
  LineHeightMode,
  PageWidthMode,
  PaperTint,
  StudioPrefs,
} from '../types';

export interface AppearanceControlsProps {
  dict: Dict;
  prefs: StudioPrefs;
  mode: 'compact' | 'full';
  onUpdatePrefs: (patch: Partial<StudioPrefs>) => void;
}

export const AppearanceControls: React.FC<AppearanceControlsProps> = ({
  dict,
  prefs,
  mode,
  onUpdatePrefs,
}) => {
  const isCompact = mode === 'compact';
  const compactLabel: React.CSSProperties = {
    fontSize: 12,
    fontWeight: 700,
    color: 'var(--ink-muted)',
    marginBottom: 8,
  };

  const canvases: { id: CanvasTheme; label: string; bg: string; paper: string }[] = [
    { id: 'meadow', label: dict.canvasMeadow, bg: 'url(/canvases/studio-meadow.webp) center/cover', paper: 'rgba(253,252,248,0.93)' },
    { id: 'mist', label: dict.canvasMist, bg: 'url(/canvases/studio-mist.webp) center/cover', paper: 'rgba(252,253,252,0.93)' },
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
    ...(isCompact ? [] : [{ id: 'full' as const, label: dict.widthFull }]),
  ];

  const canvasGrid = (
    <div className="canvas-swatch-grid" style={isCompact ? { gridTemplateColumns: 'repeat(2, 1fr)' } : undefined}>
      {canvases.map((c) => (
        <button
          key={c.id}
          type="button"
          className={`canvas-card ${prefs.canvas === c.id ? 'active' : ''}`}
          onClick={() => onUpdatePrefs({ canvas: c.id })}
        >
          <div className="canvas-preview" style={{ background: c.bg, height: isCompact ? 48 : undefined }}>
            <div className="canvas-mini-paper" style={{ background: c.paper, height: isCompact ? 26 : undefined }} />
          </div>
          <div className="canvas-card-label" style={isCompact ? { fontSize: 11.5 } : undefined}>
            {c.label}
          </div>
        </button>
      ))}
    </div>
  );

  const docThemeRow = (
    <div style={isCompact ? { display: 'grid', gridTemplateColumns: 'repeat(2, 1fr)', gap: 7 } : { display: 'flex', gap: 8, flexWrap: 'wrap' }}>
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
  );

  const fontRow = (
    <div style={isCompact ? { display: 'flex', gap: 6 } : { display: 'flex', gap: 8, flexWrap: 'wrap' }}>
      {fonts.map((f) => (
        <button
          key={f.id}
          type="button"
          className={`pill-btn ${prefs.font === f.id ? 'primary' : 'subtle'}`}
          style={isCompact ? { flex: 1, fontSize: 12 } : undefined}
          onClick={() => onUpdatePrefs({ font: f.id })}
        >
          {f.label}
        </button>
      ))}
    </div>
  );

  const fontSizeSlider = (
    <>
      <div className="settings-row" style={isCompact ? { marginBottom: 6 } : { marginTop: 6 }}>
        <span style={isCompact ? { fontSize: 12, fontWeight: 700, color: 'var(--ink-muted)' } : { fontSize: 13.5, fontWeight: 580 }}>
          {dict.fontSizeLabel}
        </span>
        <strong style={isCompact ? { fontSize: 13 } : undefined}>{prefs.fontSize}px</strong>
      </div>
      <input
        type="range"
        min={14}
        max={isCompact ? 21 : 22}
        step={1}
        value={prefs.fontSize}
        style={isCompact ? { width: '100%' } : undefined}
        onChange={(e) => onUpdatePrefs({ fontSize: parseInt(e.target.value, 10) })}
      />
    </>
  );

  const widthRow = (
    <div style={isCompact ? { display: 'flex', gap: 6 } : { display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(96px, 1fr))', gap: 8 }}>
      {widths.map((w) => (
        <button
          key={w.id}
          type="button"
          className={`pill-btn ${prefs.pageWidth === w.id ? 'primary' : 'subtle'}`}
          style={isCompact ? { flex: 1, fontSize: 12 } : undefined}
          onClick={() => onUpdatePrefs({ pageWidth: w.id })}
        >
          {w.label}
        </button>
      ))}
    </div>
  );

  if (isCompact) {
    return (
      <>
        <div><div style={compactLabel}>{dict.canvasLabel}</div>{canvasGrid}</div>
        <div><div style={compactLabel}>{dict.docThemeLabel}</div>{docThemeRow}</div>
        <div><div style={compactLabel}>{dict.fontFamilyLabel}</div>{fontRow}</div>
        <div>{fontSizeSlider}</div>
        <div><div style={compactLabel}>{dict.pageWidthLabel}</div>{widthRow}</div>
      </>
    );
  }

  const paperTints: { id: PaperTint; label: string; swatch: string }[] = [
    { id: 'default', label: dict.paperDefault, swatch: 'var(--bg-sheet)' },
    { id: 'warm', label: dict.paperWarm, swatch: '#FAF8F3' },
    { id: 'sepia', label: dict.paperSepia, swatch: '#F4ECD8' },
    { id: 'sage', label: dict.paperSage, swatch: '#F2F6F2' },
    { id: 'slate', label: dict.paperSlate, swatch: '#F4F6F9' },
  ];

  const lineHeights: { id: LineHeightMode; label: string }[] = [
    { id: 'compact', label: dict.lineCompact },
    { id: 'standard', label: dict.lineStandard },
    { id: 'relaxed', label: dict.lineRelaxed },
  ];

  return (
    <>
      <div className="settings-card">
        <div className="settings-card-title">{dict.canvasLabel}</div>
        {canvasGrid}
      </div>

      <div className="settings-card">
        <div className="settings-card-title">{dict.docThemeLabel}</div>
        {docThemeRow}
        <div className="settings-card-title" style={{ marginTop: 8 }}>{dict.paperTintLabel}</div>
        <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
          {paperTints.map((pt) => (
            <button
              key={pt.id}
              type="button"
              className={`pill-btn ${prefs.paperTint === pt.id ? 'primary' : 'subtle'}`}
              onClick={() => onUpdatePrefs({ paperTint: pt.id })}
            >
              <span className="paper-dot" style={{ background: pt.swatch }} />
              <span>{pt.label}</span>
            </button>
          ))}
        </div>
      </div>

      <div className="settings-card">
        <div className="settings-card-title">{dict.fontFamilyLabel}</div>
        {fontRow}
        {fontSizeSlider}
        <div className="settings-card-title" style={{ marginTop: 6 }}>{dict.lineHeightLabel}</div>
        <div style={{ display: 'flex', gap: 8 }}>
          {lineHeights.map((lh) => (
            <button
              key={lh.id}
              type="button"
              className={`pill-btn ${prefs.lineHeight === lh.id ? 'primary' : 'subtle'}`}
              style={{ flex: 1 }}
              onClick={() => onUpdatePrefs({ lineHeight: lh.id })}
            >
              {lh.label}
            </button>
          ))}
        </div>
        <div className="settings-card-title" style={{ marginTop: 6 }}>{dict.pageWidthLabel}</div>
        {widthRow}
      </div>
    </>
  );
};
