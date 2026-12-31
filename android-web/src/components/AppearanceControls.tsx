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
import { SegmentedControl } from './SegmentedControl';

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
  const isDark = prefs.canvas === 'obsidian-dark' || prefs.canvas === 'nocturne';
  const compactLabel: React.CSSProperties = {
    fontSize: 11.5,
    fontWeight: 650,
    letterSpacing: '0.02em',
    color: 'var(--ink-muted)',
    marginBottom: 8,
  };

  const canvases: {
    id: CanvasTheme;
    label: string;
    bg: string;
    rail: string;
    paper: string;
    accent: string;
    dark: boolean;
  }[] = [
    {
      id: 'meadow',
      label: dict.canvasMeadow,
      bg: 'url(/canvases/studio-meadow.webp) center/cover',
      rail: 'rgba(248,247,242,0.82)',
      paper: 'rgba(254,253,250,0.95)',
      accent: '#22664b',
      dark: false,
    },
    {
      id: 'mist',
      label: dict.canvasMist,
      bg: 'url(/canvases/studio-mist.webp) center/cover',
      rail: 'rgba(246,250,249,0.82)',
      paper: 'rgba(252,254,253,0.95)',
      accent: '#286a64',
      dark: false,
    },
    {
      id: 'paper',
      label: dict.canvasPaper,
      bg: '#eee9de',
      rail: '#e5dfd2',
      paper: '#fcfbf7',
      accent: '#2b5ba5',
      dark: false,
    },
    {
      id: 'studio',
      label: dict.canvasStudio,
      bg: '#eef1f5',
      rail: '#e7ebf1',
      paper: '#ffffff',
      accent: '#2563eb',
      dark: false,
    },
    {
      id: 'obsidian-dark',
      label: dict.canvasObsidianDark,
      bg: '#0e1014',
      rail: '#171b22',
      paper: '#1e232c',
      accent: '#3fb286',
      dark: true,
    },
    {
      id: 'nocturne',
      label: dict.canvasNocturne,
      bg: 'url(/canvases/studio-nocturne.webp) center 70%/cover',
      rail: 'rgba(15,24,38,0.80)',
      paper: 'rgba(22,34,52,0.92)',
      accent: '#47ba98',
      dark: true,
    },
  ];

  const docThemes: { value: DocTheme; label: string }[] = [
    { value: 'craft', label: dict.themeCraft },
    { value: 'feishu', label: dict.themeFeishu },
    { value: 'notion', label: dict.themeNotion },
    { value: 'obsidian', label: dict.themeObsidian },
  ];

  const fonts: { value: FontPersonality; label: string }[] = [
    { value: 'sans', label: dict.fontSans },
    { value: 'serif', label: dict.fontSerif },
    { value: 'mono', label: dict.fontMono },
  ];

  const widths: { value: PageWidthMode; label: string }[] = [
    { value: 'narrow', label: dict.widthNarrow },
    { value: 'standard', label: dict.widthStandard },
    { value: 'wide', label: dict.widthWide },
    ...(isCompact ? [] : [{ value: 'full' as const, label: dict.widthFull }]),
  ];

  const minFont = 14;
  const maxFont = isCompact ? 21 : 22;
  const fontPct = Math.round(((prefs.fontSize - minFont) / (maxFont - minFont)) * 100);

  const canvasGrid = (
    <div className="canvas-swatch-grid" style={isCompact ? { gridTemplateColumns: 'repeat(2, 1fr)' } : undefined}>
      {canvases.map((c) => (
        <button
          key={c.id}
          type="button"
          className={`canvas-card ${prefs.canvas === c.id ? 'active' : ''}`}
          aria-pressed={prefs.canvas === c.id}
          onClick={() => onUpdatePrefs({ canvas: c.id })}
        >
          <div className="canvas-preview" style={{ background: c.bg, height: isCompact ? 54 : 68 }}>
            <div className={`canvas-mini-window ${c.dark ? 'is-dark' : ''}`}>
              <span className="canvas-mini-rail" style={{ background: c.rail }}>
                <i style={{ background: c.accent }} />
                <i />
                <i />
              </span>
              <span className="canvas-mini-paper" style={{ background: c.paper }}>
                <span className="canvas-mini-accent" style={{ background: c.accent }} />
                <span className="canvas-mini-line w-80" />
                <span className="canvas-mini-line w-56" />
              </span>
            </div>
          </div>
          <div className="canvas-card-label" style={isCompact ? { fontSize: 11.5 } : undefined}>
            {c.label}
          </div>
        </button>
      ))}
    </div>
  );

  const docThemeRow = (
    <SegmentedControl
      options={docThemes}
      value={prefs.docTheme}
      onChange={(docTheme) => onUpdatePrefs({ docTheme })}
      fullWidth
      size={isCompact ? 'sm' : 'md'}
      ariaLabel={dict.docThemeLabel}
    />
  );

  const fontRow = (
    <SegmentedControl
      options={fonts}
      value={prefs.font}
      onChange={(font) => onUpdatePrefs({ font })}
      fullWidth
      size={isCompact ? 'sm' : 'md'}
      ariaLabel={dict.fontFamilyLabel}
    />
  );

  const fontSizeSlider = (
    <>
      <div className="settings-row" style={isCompact ? { marginBottom: 6 } : { marginTop: 6 }}>
        <span style={isCompact ? { fontSize: 11.5, fontWeight: 650, color: 'var(--ink-muted)' } : { fontSize: 13.5, fontWeight: 580 }}>
          {dict.fontSizeLabel}
        </span>
        <strong style={{ fontSize: isCompact ? 13 : 14, fontVariantNumeric: 'tabular-nums' }}>
          {prefs.fontSize}px
        </strong>
      </div>
      <input
        type="range"
        className="studio-range"
        aria-label={dict.fontSizeLabel}
        min={minFont}
        max={maxFont}
        step={1}
        value={prefs.fontSize}
        style={{ width: '100%', ['--range-pct' as string]: `${fontPct}%` }}
        onChange={(e) => onUpdatePrefs({ fontSize: parseInt(e.target.value, 10) })}
      />
    </>
  );

  const widthRow = (
    <SegmentedControl
      options={widths}
      value={prefs.pageWidth === 'full' && isCompact ? 'wide' : prefs.pageWidth}
      onChange={(pageWidth) => onUpdatePrefs({ pageWidth })}
      fullWidth
      size={isCompact ? 'sm' : 'md'}
      ariaLabel={dict.pageWidthLabel}
    />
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
    { id: 'default', label: dict.paperDefault, swatch: isDark ? '#181c22' : '#fcfbf8' },
    { id: 'warm', label: dict.paperWarm, swatch: isDark ? '#23201c' : '#FAF8F3' },
    { id: 'sepia', label: dict.paperSepia, swatch: isDark ? '#262019' : '#F4ECD8' },
    { id: 'sage', label: dict.paperSage, swatch: isDark ? '#1b221e' : '#F2F6F2' },
    { id: 'slate', label: dict.paperSlate, swatch: isDark ? '#1b1f27' : '#F4F6F9' },
  ];

  const lineHeights: { value: LineHeightMode; label: string }[] = [
    { value: 'compact', label: dict.lineCompact },
    { value: 'standard', label: dict.lineStandard },
    { value: 'relaxed', label: dict.lineRelaxed },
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
              className={`tint-chip ${prefs.paperTint === pt.id ? 'active' : ''}`}
              aria-pressed={prefs.paperTint === pt.id}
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
        <SegmentedControl
          options={lineHeights}
          value={prefs.lineHeight}
          onChange={(lineHeight) => onUpdatePrefs({ lineHeight })}
          fullWidth
          size="md"
          ariaLabel={dict.lineHeightLabel}
        />
        <div className="settings-card-title" style={{ marginTop: 6 }}>{dict.pageWidthLabel}</div>
        {widthRow}
      </div>
    </>
  );
};
