export interface CoverSeries {
  id: 'originals' | 'gradient' | 'aurora' | 'landscape' | 'geometry';
  labelKey: 'seriesOriginals' | 'seriesGradient' | 'seriesAurora' | 'seriesLandscape' | 'seriesGeometry';
  items: string[];
}

export const COVER_SERIES: CoverSeries[] = [
  {
    id: 'originals',
    labelKey: 'seriesOriginals',
    items: ['studio-meadow', 'studio-mist', 'studio-nocturne'],
  },
  {
    id: 'gradient',
    labelKey: 'seriesGradient',
    items: ['gradient-1', 'gradient-2', 'gradient-3', 'gradient-4', 'gradient-5', 'gradient-6', 'gradient-7', 'gradient-8'],
  },
  {
    id: 'aurora',
    labelKey: 'seriesAurora',
    items: ['aurora-1', 'aurora-2', 'aurora-3', 'aurora-4', 'aurora-5', 'aurora-6'],
  },
  {
    id: 'landscape',
    labelKey: 'seriesLandscape',
    items: ['landscape-1', 'landscape-2', 'landscape-3', 'landscape-4', 'landscape-5', 'landscape-6'],
  },
  {
    id: 'geometry',
    labelKey: 'seriesGeometry',
    items: ['geometry-1', 'geometry-2', 'geometry-3', 'geometry-4', 'geometry-5', 'geometry-6'],
  },
];

export const DOC_ICONS = [
  '✦', '🌿', '📝', '📚', '💡', '🎨', '🧭', '📌', '🗂️', '🔬',
  '🧪', '📐', '🗺️', '🪴', '☀️', '🌙', '🌊', '🏔️', '🎯', '⚡',
  '🦊', '🐱', '🪶', '📖', '🏛️', '🎵', '📷', '🧩', '🚀', '✨',
];

export const CALLOUT_COLORS = [
  { key: 'light-blue', border: 'blue', label: 'Blue', dot: '#3a85f7' },
  { key: 'light-green', border: 'green', label: 'Green', dot: '#008658' },
  { key: 'light-yellow', border: 'yellow', label: 'Amber', dot: '#d4a100' },
  { key: 'light-orange', border: 'orange', label: 'Orange', dot: '#d97c00' },
  { key: 'light-red', border: 'red', label: 'Crimson', dot: '#cb0424' },
  { key: 'light-purple', border: 'purple', label: 'Violet', dot: '#6425d0' },
  { key: 'light-gray', border: 'gray', label: 'Neutral', dot: '#868b90' },
];

export const INK_COLORS = [
  { key: '', label: 'Default', swatch: 'currentColor' },
  { key: 'gray', label: 'Gray', swatch: '#787774' },
  { key: 'red', label: 'Red', swatch: '#cb0424' },
  { key: 'orange', label: 'Orange', swatch: '#d9730d' },
  { key: 'yellow', label: 'Amber', swatch: '#cb912f' },
  { key: 'green', label: 'Green', swatch: '#008658' },
  { key: 'blue', label: 'Blue', swatch: '#245bdb' },
  { key: 'purple', label: 'Purple', swatch: '#6425d0' },
];

export const HIGHLIGHT_COLORS = [
  { key: '', label: 'None', swatch: 'transparent' },
  { key: 'light-yellow', label: 'Yellow', swatch: '#fef08a' },
  { key: 'light-green', label: 'Mint', swatch: '#bbf7d0' },
  { key: 'light-blue', label: 'Sky', swatch: '#bfdbfe' },
  { key: 'light-orange', label: 'Peach', swatch: '#fed7aa' },
  { key: 'light-red', label: 'Rose', swatch: '#fecaca' },
  { key: 'light-purple', label: 'Lavender', swatch: '#ddd6fe' },
  { key: 'light-gray', label: 'Fog', swatch: '#e5e7eb' },
];

export const DB_PILL_PALETTE = [
  { bg: 'rgba(220, 38, 38, 0.13)', fg: '#b91c1c', darkBg: 'rgba(248, 113, 113, 0.2)', darkFg: '#fca5a5' },
  { bg: 'rgba(217, 119, 6, 0.14)', fg: '#b45309', darkBg: 'rgba(251, 191, 36, 0.2)', darkFg: '#fcd34d' },
  { bg: 'rgba(22, 163, 74, 0.13)', fg: '#15803d', darkBg: 'rgba(74, 222, 128, 0.2)', darkFg: '#86efac' },
  { bg: 'rgba(13, 148, 136, 0.13)', fg: '#0f766e', darkBg: 'rgba(45, 212, 191, 0.2)', darkFg: '#5eead4' },
  { bg: 'rgba(37, 99, 235, 0.13)', fg: '#1d4ed8', darkBg: 'rgba(96, 165, 250, 0.2)', darkFg: '#93c5fd' },
  { bg: 'rgba(124, 58, 237, 0.13)', fg: '#6d28d9', darkBg: 'rgba(167, 139, 250, 0.2)', darkFg: '#c4b5fd' },
  { bg: 'rgba(219, 39, 119, 0.13)', fg: '#be185d', darkBg: 'rgba(244, 114, 182, 0.2)', darkFg: '#f9a8d4' },
  { bg: 'rgba(71, 85, 105, 0.13)', fg: '#334155', darkBg: 'rgba(148, 163, 184, 0.22)', darkFg: '#cbd5e1' },
  { bg: 'rgba(180, 83, 9, 0.14)', fg: '#92400e', darkBg: 'rgba(251, 146, 60, 0.2)', darkFg: '#fdba74' },
  { bg: 'rgba(100, 116, 139, 0.14)', fg: '#475569', darkBg: 'rgba(148, 163, 184, 0.2)', darkFg: '#cbd5e1' },
];
