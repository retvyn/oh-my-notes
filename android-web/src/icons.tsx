import type { FC, ReactNode } from 'react';

interface IconProps {
  size?: number;
  className?: string;
  strokeWidth?: number;
}

type SvgNode =
  | string
  | ['c', number, number, number, string?]
  | ['r', number, number, number, number, number?];

function renderNode(n: SvgNode, key: number): ReactNode {
  if (typeof n === 'string') return <path key={key} d={n} />;
  if (n[0] === 'c') {
    const [, cx, cy, r, fill] = n;
    const fillProps =
      fill === 'current' ? { fill: 'currentColor', stroke: 'none' } : fill ? { fill } : {};
    return <circle key={key} cx={cx} cy={cy} r={r} {...fillProps} />;
  }
  const [, x, y, width, height, rx] = n;
  return <rect key={key} x={x} y={y} width={width} height={height} rx={rx} />;
}

function icon(nodes: SvgNode[], defaultSize = 17, defaultStroke = 1.75): FC<IconProps> {
  return ({ size = defaultSize, strokeWidth = defaultStroke, className }) => (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      {nodes.map(renderNode)}
    </svg>
  );
}

export const IconSidebar = icon([['r', 3, 4, 18, 16, 3], 'M9 4v16'], 18);
export const IconSearch = icon([['c', 11, 11, 7], 'M16.65 16.65L21 21'], 18);
export const IconPlus = icon(['M12 5v14M5 12h14'], 18, 1.9);
export const IconBack = icon(['M15 18l-6-6 6-6'], 18, 1.85);
export const IconChevronRight = icon(['M9 18l6-6-6-6'], 15, 1.8);
export const IconChevronDown = icon(['M6 9l6 6 6-6'], 15, 1.8);
export const IconClose = icon(['M18 6L6 18M6 6l12 12'], 18, 1.8);
export const IconDoc = icon(['M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5M9 13h6M9 17h4'], 18, 1.7);
export const IconFolder = icon(['M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z'], 18, 1.7);
export const IconBoard = icon([['r', 3, 4, 18, 16, 2.5], ['c', 9, 10, 2], 'M14 9l3 3-3 3M7 16c2-2 4-2 6 0'], 18, 1.7);
export const IconDatabase = icon([['r', 3, 4, 18, 16, 2.5], 'M3 9h18M3 14.5h18M9.5 9v11'], 18, 1.7);
export const IconPin = icon(['M12 17v5M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z'], 17, 1.7);
export const IconClock = icon([['c', 12, 12, 9], 'M12 7v5l3.5 2'], 17, 1.7);
export const IconTrash = icon(['M3 6h18M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6'], 17, 1.7);
export const IconSettings = icon([['c', 12, 12, 3], 'M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z'], 18, 1.7);
export const IconGrid = icon([['r', 3, 3, 7.5, 7.5, 1.5], ['r', 13.5, 3, 7.5, 7.5, 1.5], ['r', 3, 13.5, 7.5, 7.5, 1.5], ['r', 13.5, 13.5, 7.5, 7.5, 1.5]]);
export const IconList = icon(['M8 6h13M8 12h13M8 18h13', ['c', 4, 6, 1, 'current'], ['c', 4, 12, 1, 'current'], ['c', 4, 18, 1, 'current']]);
export const IconMore = icon([['c', 5, 12, 1.4, 'current'], ['c', 12, 12, 1.4, 'current'], ['c', 19, 12, 1.4, 'current']], 18, 1.8);
export const IconPalette = icon([['c', 12, 12, 9], ['c', 9.5, 9, 1.1, 'current'], ['c', 14.5, 9, 1.1, 'current'], ['c', 8, 13.5, 1.1, 'current'], ['c', 15, 14, 1.6, 'current']], 18, 1.7);
export const IconInspector = icon([['r', 3, 4, 18, 16, 3], 'M15 4v16'], 18);
export const IconHistory = icon(['M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5M12 7v5l3.5 2'], 17, 1.7);
export const IconImage = icon([['r', 3, 4, 18, 16, 2.5], ['c', 8.5, 9.5, 1.5], 'M21 16l-5.5-5.5L7 19'], 17, 1.7);
export const IconSparkle = icon(['M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z'], 17, 1.7);
export const IconUndo = icon(['M9 14L4 9l5-5M20 20v-7a4 4 0 0 0-4-4H4'], 17, 1.8);
export const IconRedo = icon(['M15 14l5-5-5-5M4 20v-7a4 4 0 0 1 4-4h12'], 17, 1.8);
export const IconCheck = icon(['M20 6L9 17l-5-5'], 16, 2.2);
export const IconCopy = icon([['r', 9, 9, 11, 11, 2], 'M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1'], 16);
export const IconShare = icon(['M4 12v7a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-7M16 6l-4-4-4 4M12 2v13']);
export const IconKanban = icon([['r', 3, 4, 5, 15, 1.2], ['r', 9.5, 4, 5, 10, 1.2], ['r', 16, 4, 5, 13, 1.2]], 16);
export const IconKeyboardHide = icon([['r', 3, 4, 18, 11, 2], 'M7 8h.01M11 8h.01M15 8h.01M8 12h8M9 18l3 3 3-3']);
export const IconArrowUp = icon(['M12 19V5M6 11l6-6 6 6'], 16, 1.9);
export const IconArrowDown = icon(['M12 5v14M6 13l6 6 6-6'], 16, 1.9);
export const IconCode = icon(['M16 18l6-6-6-6M8 6l-6 6 6 6'], 16, 1.8);
export const IconLink = icon(['M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71'], 16, 1.8);
export const IconRestore = icon(['M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5'], 16, 1.8);
export const IconCursor = icon(['M5 3l14 7.5-6.2 1.8-2.6 6.2z']);
export const IconHand = icon(['M18 11V6a2 2 0 0 0-4 0v4M14 10V4a2 2 0 0 0-4 0v6M10 10.5V6a2 2 0 0 0-4 0v8M6 12a2 2 0 0 0-2 2v1a7 7 0 0 0 14 0v-4a2 2 0 0 0-4 0']);
export const IconPen = icon(['M12 20h9M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z']);
export const IconRect = icon([['r', 4, 5, 16, 14, 2.5]]);
export const IconCircle = icon([['c', 12, 12, 8]]);
export const IconDiamond = icon(['M12 3l9 9-9 9-9-9z']);
export const IconArrowUpRight = icon(['M6 18L18 6M9 6h9v9']);
export const IconSlashLine = icon(['M5 19L19 5']);
export const IconType = icon(['M4 7V4h16v3M9 20h6M12 4v16']);
export const IconStickyNote = icon(['M15.5 3H5a2 2 0 0 0-2 2v14c0 1.1.9 2 2 2h14a2 2 0 0 0 2-2V8.5L15.5 3ZM15 3v6h6']);
export const IconEraser = icon(['m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21M22 21H7M5 11l9 9']);
export const IconCloud = icon(['M17.5 19H7a4.5 4.5 0 0 1-.5-8.97A6 6 0 0 1 18.2 9.1 4 4 0 0 1 17.5 19Z']);
export const IconSync = icon(['M21 12a9 9 0 0 0-15.5-6.36L3 8M3 3v5h5M3 12a9 9 0 0 0 15.5 6.36L21 16M21 21v-5h-5']);
export const IconShield = icon(['M12 3l7 3v5c0 4.5-3 8.2-7 10-4-1.8-7-5.5-7-10V6l7-3ZM9.5 12.2L11.3 14 15 10']);
export const IconSliders = icon(['M4 6h16M4 12h16M4 18h16', ['c', 9, 6, 2, 'var(--bg-popover)'], ['c', 15, 12, 2, 'var(--bg-popover)'], ['c', 10, 18, 2, 'var(--bg-popover)']]);
export const IconGlobe = icon([['c', 12, 12, 9], 'M3 12h18M12 3a14 14 0 0 1 0 18 14 14 0 0 1 0-18Z']);
export const IconHardDrive = icon([['r', 3, 13, 18, 7, 2], 'M5.5 13 7.5 5.5A2 2 0 0 1 9.4 4h5.2a2 2 0 0 1 1.9 1.5L18.5 13', ['c', 7.5, 16.5, 0.8, 'current']]);
export const IconServer = icon([['r', 3, 4, 18, 6.5, 2], ['r', 3, 13.5, 18, 6.5, 2], ['c', 7, 7.25, 0.9, 'current'], ['c', 7, 16.75, 0.9, 'current']]);
export const IconEdit = icon(['M12 20h9M16.5 3.5a2.12 2.12 0 0 1 3 3L8 18l-4 1 1-4 11.5-11.5Z']);
export const IconDownload = icon(['M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3'], 16, 1.8);
export const IconUpload = icon(['M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M17 8l-5-5-5 5M12 3v12'], 16, 1.8);

/* Unified editorial block & feedback icons (replacing raw Unicode & emoji chrome) */
export const IconParagraph = icon(['M13 4v16M17 4v16M19 4H9.5a4.5 4.5 0 0 0 0 9H13'], 16, 1.75);
export const IconHeading1 = icon(['M4 6v12M12 6v12M4 12h8M17 10l2-2v10'], 16, 1.75);
export const IconHeading2 = icon(['M4 6v12M12 6v12M4 12h8M16 10a2 2 0 1 1 4 0c0 1.4-2 2.5-4 4.5V18h4'], 16, 1.75);
export const IconHeading3 = icon(['M4 6v12M12 6v12M4 12h8M16 9.5a2 2 0 1 1 2 2.5 2 2 0 1 1-2 2.5'], 16, 1.75);
export const IconTodo = icon([['r', 4, 4, 16, 16, 3.5], 'M8.5 12.2l2.4 2.4 4.8-5.1'], 16, 1.75);
export const IconOrderedList = icon(['M10 6h11M10 12h11M10 18h11M4 6h1v4M4 10h2M6 18H4c0-1 2-2 2-3s-1-1.5-2-1'], 16, 1.75);
export const IconQuote = icon(['M4 6v12M9 8h11M9 12h9M9 16h7'], 16, 1.75);
export const IconCallout = icon([['r', 3, 4, 18, 16, 3], 'M12 8v4M12 16h.01'], 16, 1.75);
export const IconDivider = icon(['M4 12h16M8 8h8M8 16h8'], 16, 1.75);
export const IconTable = icon([['r', 3, 4, 18, 16, 2.5], 'M3 10h18M9 4v16M15 4v16'], 16, 1.75);
export const IconCheckCircle = icon([['c', 12, 12, 9], 'M8.5 12.3l2.3 2.3 4.8-5.2'], 16, 1.85);
export const IconAlertCircle = icon([['c', 12, 12, 9], 'M12 8v4.5M12 16h.01'], 16, 1.85);
export const IconInfo = icon([['c', 12, 12, 9], 'M12 11v5M12 8h.01'], 16, 1.85);

export const IconStar: FC<IconProps & { filled?: boolean }> = ({
  size = 15,
  filled = false,
  className,
  strokeWidth = 1.7,
}) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill={filled ? 'currentColor' : 'none'}
    stroke="currentColor"
    strokeWidth={strokeWidth}
    strokeLinecap="round"
    strokeLinejoin="round"
    className={className}
    aria-hidden="true"
  >
    <path d="M12 2.8l2.82 5.72 6.31.92-4.57 4.45 1.08 6.29L12 17.2l-5.64 2.98 1.08-6.29L2.87 9.44l6.31-.92L12 2.8z" />
  </svg>
);

export const IconFolioFolder = () => (
  <svg width="56" height="44" viewBox="0 0 56 44" fill="none" aria-hidden="true">
    <rect x="6" y="4" width="38" height="28" rx="5" fill="var(--bg-surface)" stroke="var(--line-strong)" strokeWidth="1.2" />
    <line x1="12" y1="11" x2="34" y2="11" stroke="var(--line-strong)" strokeWidth="1.5" strokeLinecap="round" />
    <line x1="12" y1="16" x2="27" y2="16" stroke="var(--line-subtle)" strokeWidth="1.5" strokeLinecap="round" />
    <path
      d="M2 13C2 10.7909 3.79086 9 6 9H19.4C20.55 9 21.64 9.5 22.4 10.36L24.6 12.84C25.36 13.7 26.45 14.2 27.6 14.2H50C52.2091 14.2 54 15.9909 54 18.2V36C54 38.7614 51.7614 41 49 41H7C4.23858 41 2 38.7614 2 36V13Z"
      fill="var(--accent)"
      fillOpacity="0.18"
      stroke="var(--accent)"
      strokeWidth="1.5"
    />
  </svg>
);
