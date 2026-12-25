import React from 'react';

interface IconProps {
  size?: number;
  className?: string;
  strokeWidth?: number;
}

const base = (size: number, strokeWidth: number, className?: string) => ({
  width: size,
  height: size,
  viewBox: '0 0 24 24',
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth,
  strokeLinecap: 'round' as const,
  strokeLinejoin: 'round' as const,
  className,
  'aria-hidden': true,
});

export const IconMenu = ({ size = 18, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="4" y1="7" x2="20" y2="7" />
    <line x1="4" y1="12" x2="20" y2="12" />
    <line x1="4" y1="17" x2="15" y2="17" />
  </svg>
);

export const IconSidebar = ({ size = 18, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="4" width="18" height="16" rx="3" />
    <line x1="9" y1="4" x2="9" y2="20" />
  </svg>
);

export const IconSearch = ({ size = 18, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <circle cx="11" cy="11" r="7" />
    <line x1="16.65" y1="16.65" x2="21" y2="21" />
  </svg>
);

export const IconPlus = ({ size = 18, strokeWidth = 1.9, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="12" y1="5" x2="12" y2="19" />
    <line x1="5" y1="12" x2="19" y2="12" />
  </svg>
);

export const IconBack = ({ size = 18, strokeWidth = 1.85, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polyline points="15 18 9 12 15 6" />
  </svg>
);

export const IconChevronRight = ({ size = 15, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polyline points="9 18 15 12 9 6" />
  </svg>
);

export const IconClose = ({ size = 18, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="18" y1="6" x2="6" y2="18" />
    <line x1="6" y1="6" x2="18" y2="18" />
  </svg>
);

export const IconDoc = ({ size = 18, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" />
    <polyline points="14 3 14 8 19 8" />
    <line x1="9" y1="13" x2="15" y2="13" />
    <line x1="9" y1="17" x2="13" y2="17" />
  </svg>
);

export const IconFolder = ({ size = 18, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
  </svg>
);

export const IconBoard = ({ size = 18, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <circle cx="9" cy="10" r="2" />
    <path d="M14 9l3 3-3 3" />
    <path d="M7 16c2-2 4-2 6 0" />
  </svg>
);

export const IconDatabase = ({ size = 18, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <line x1="3" y1="9" x2="21" y2="9" />
    <line x1="3" y1="14.5" x2="21" y2="14.5" />
    <line x1="9.5" y1="9" x2="9.5" y2="20" />
  </svg>
);

export const IconPin = ({ size = 17, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M12 17v5" />
    <path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z" />
  </svg>
);

export const IconClock = ({ size = 17, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <circle cx="12" cy="12" r="9" />
    <polyline points="12 7 12 12 15.5 14" />
  </svg>
);

export const IconTrash = ({ size = 17, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polyline points="3 6 5 6 21 6" />
    <path d="M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2" />
    <path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6" />
  </svg>
);

export const IconSettings = ({ size = 18, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <circle cx="12" cy="12" r="3" />
    <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
  </svg>
);

export const IconGrid = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="3" width="7.5" height="7.5" rx="1.5" />
    <rect x="13.5" y="3" width="7.5" height="7.5" rx="1.5" />
    <rect x="3" y="13.5" width="7.5" height="7.5" rx="1.5" />
    <rect x="13.5" y="13.5" width="7.5" height="7.5" rx="1.5" />
  </svg>
);

export const IconList = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="8" y1="6" x2="21" y2="6" />
    <line x1="8" y1="12" x2="21" y2="12" />
    <line x1="8" y1="18" x2="21" y2="18" />
    <circle cx="4" cy="6" r="1" fill="currentColor" stroke="none" />
    <circle cx="4" cy="12" r="1" fill="currentColor" stroke="none" />
    <circle cx="4" cy="18" r="1" fill="currentColor" stroke="none" />
  </svg>
);

export const IconMore = ({ size = 18, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <circle cx="5" cy="12" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="19" cy="12" r="1.4" fill="currentColor" stroke="none" />
  </svg>
);

export const IconPalette = ({ size = 18, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <circle cx="12" cy="12" r="9" />
    <circle cx="9.5" cy="9" r="1.1" fill="currentColor" stroke="none" />
    <circle cx="14.5" cy="9" r="1.1" fill="currentColor" stroke="none" />
    <circle cx="8" cy="13.5" r="1.1" fill="currentColor" stroke="none" />
    <circle cx="15" cy="14" r="1.6" fill="currentColor" stroke="none" />
  </svg>
);

export const IconInspector = ({ size = 18, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="4" width="18" height="16" rx="3" />
    <line x1="15" y1="4" x2="15" y2="20" />
  </svg>
);

export const IconHistory = ({ size = 17, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M3 12a9 9 0 1 0 3-6.7L3 8" />
    <polyline points="3 3 3 8 8 8" />
    <polyline points="12 7 12 12 15 14" />
  </svg>
);

export const IconImage = ({ size = 17, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <circle cx="8.5" cy="9.5" r="1.5" />
    <polyline points="21 16 15.5 10.5 7 19" />
  </svg>
);

export const IconSparkle = ({ size = 17, strokeWidth = 1.7, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z" />
  </svg>
);

export const IconUndo = ({ size = 17, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polyline points="9 14 4 9 9 4" />
    <path d="M20 20v-7a4 4 0 0 0-4-4H4" />
  </svg>
);

export const IconRedo = ({ size = 17, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polyline points="15 14 20 9 15 4" />
    <path d="M4 20v-7a4 4 0 0 1 4-4h12" />
  </svg>
);

export const IconCheck = ({ size = 16, strokeWidth = 2.2, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polyline points="20 6 9 17 4 12" />
  </svg>
);

export const IconCopy = ({ size = 16, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="9" y="9" width="11" height="11" rx="2" />
    <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
  </svg>
);

export const IconShare = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M4 12v7a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-7" />
    <polyline points="16 6 12 2 8 6" />
    <line x1="12" y1="2" x2="12" y2="15" />
  </svg>
);

export const IconKanban = ({ size = 16, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="4" width="5" height="15" rx="1.2" />
    <rect x="9.5" y="4" width="5" height="10" rx="1.2" />
    <rect x="16" y="4" width="5" height="13" rx="1.2" />
  </svg>
);

export const IconKeyboardHide = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="4" width="18" height="11" rx="2" />
    <line x1="7" y1="8" x2="7.01" y2="8" />
    <line x1="11" y1="8" x2="11.01" y2="8" />
    <line x1="15" y1="8" x2="15.01" y2="8" />
    <line x1="8" y1="12" x2="16" y2="12" />
    <polyline points="9 18 12 21 15 18" />
  </svg>
);

export const IconArrowUp = ({ size = 16, strokeWidth = 1.9, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="12" y1="19" x2="12" y2="5" />
    <polyline points="6 11 12 5 18 11" />
  </svg>
);

export const IconArrowDown = ({ size = 16, strokeWidth = 1.9, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="12" y1="5" x2="12" y2="19" />
    <polyline points="6 13 12 19 18 13" />
  </svg>
);

export const IconCode = ({ size = 16, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polyline points="16 18 22 12 16 6" />
    <polyline points="8 6 2 12 8 18" />
  </svg>
);

export const IconLink = ({ size = 16, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71" />
    <path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" />
  </svg>
);

export const IconRestore = ({ size = 16, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M3 12a9 9 0 1 0 3-6.7L3 8" />
    <polyline points="3 3 3 8 8 8" />
  </svg>
);

export const IconCursor = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M5 3l14 7.5-6.2 1.8-2.6 6.2z" />
  </svg>
);

export const IconHand = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M18 11V6a2 2 0 0 0-4 0v4" />
    <path d="M14 10V4a2 2 0 0 0-4 0v6" />
    <path d="M10 10.5V6a2 2 0 0 0-4 0v8" />
    <path d="M6 12a2 2 0 0 0-2 2v1a7 7 0 0 0 14 0v-4a2 2 0 0 0-4 0" />
  </svg>
);

export const IconPen = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M12 20h9" />
    <path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z" />
  </svg>
);

export const IconRect = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="4" y="5" width="16" height="14" rx="2.5" />
  </svg>
);

export const IconCircle = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <circle cx="12" cy="12" r="8" />
  </svg>
);

export const IconDiamond = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polygon points="12 3 21 12 12 21 3 12 12 3" />
  </svg>
);

export const IconArrowUpRight = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="6" y1="18" x2="18" y2="6" />
    <polyline points="9 6 18 6 18 15" />
  </svg>
);

export const IconSlashLine = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="5" y1="19" x2="19" y2="5" />
  </svg>
);

export const IconType = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <polyline points="4 7 4 4 20 4 20 7" />
    <line x1="9" y1="20" x2="15" y2="20" />
    <line x1="12" y1="4" x2="12" y2="20" />
  </svg>
);

export const IconStickyNote = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M15.5 3H5a2 2 0 0 0-2 2v14c0 1.1.9 2 2 2h14a2 2 0 0 0 2-2V8.5L15.5 3Z" />
    <polyline points="15 3 15 9 21 9" />
  </svg>
);

export const IconEraser = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21" />
    <path d="M22 21H7" />
    <path d="m5 11 9 9" />
  </svg>
);

export const IconCloud = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M17.5 19H7a4.5 4.5 0 0 1-.5-8.97A6 6 0 0 1 18.2 9.1 4 4 0 0 1 17.5 19Z" />
  </svg>
);

export const IconSync = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M21 12a9 9 0 0 0-15.5-6.36L3 8" />
    <polyline points="3 3 3 8 8 8" />
    <path d="M3 12a9 9 0 0 0 15.5 6.36L21 16" />
    <polyline points="21 21 21 16 16 16" />
  </svg>
);

export const IconShield = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M12 3l7 3v5c0 4.5-3 8.2-7 10-4-1.8-7-5.5-7-10V6l7-3Z" />
    <polyline points="9.5 12.2 11.3 14 15 10" />
  </svg>
);

export const IconSliders = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <line x1="4" y1="6" x2="20" y2="6" />
    <line x1="4" y1="12" x2="20" y2="12" />
    <line x1="4" y1="18" x2="20" y2="18" />
    <circle cx="9" cy="6" r="2" fill="var(--bg-popover)" />
    <circle cx="15" cy="12" r="2" fill="var(--bg-popover)" />
    <circle cx="10" cy="18" r="2" fill="var(--bg-popover)" />
  </svg>
);

export const IconGlobe = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <circle cx="12" cy="12" r="9" />
    <line x1="3" y1="12" x2="21" y2="12" />
    <path d="M12 3a14 14 0 0 1 0 18 14 14 0 0 1 0-18Z" />
  </svg>
);

export const IconHardDrive = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="13" width="18" height="7" rx="2" />
    <path d="M5.5 13 7.5 5.5A2 2 0 0 1 9.4 4h5.2a2 2 0 0 1 1.9 1.5L18.5 13" />
    <circle cx="7.5" cy="16.5" r="0.8" fill="currentColor" stroke="none" />
  </svg>
);

export const IconServer = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="3" y="4" width="18" height="6.5" rx="2" />
    <rect x="3" y="13.5" width="18" height="6.5" rx="2" />
    <circle cx="7" cy="7.25" r="0.9" fill="currentColor" stroke="none" />
    <circle cx="7" cy="16.75" r="0.9" fill="currentColor" stroke="none" />
  </svg>
);

export const IconRotate = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <rect x="5" y="3" width="10" height="15" rx="2" />
    <path d="M19 10v5a4 4 0 0 1-4 4h-2" />
    <polyline points="15 17 13 19 15 21" />
  </svg>
);

export const IconInfo = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <circle cx="12" cy="12" r="9" />
    <line x1="12" y1="16" x2="12" y2="11.5" />
    <circle cx="12" cy="8.2" r="0.8" fill="currentColor" stroke="none" />
  </svg>
);

export const IconEdit = ({ size = 17, strokeWidth = 1.75, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M12 20h9" />
    <path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L8 18l-4 1 1-4 11.5-11.5Z" />
  </svg>
);

export const IconDownload = ({ size = 16, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
    <polyline points="7 10 12 15 17 10" />
    <line x1="12" y1="15" x2="12" y2="3" />
  </svg>
);

export const IconUpload = ({ size = 16, strokeWidth = 1.8, className }: IconProps) => (
  <svg {...base(size, strokeWidth, className)}>
    <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
    <polyline points="17 8 12 3 7 8" />
    <line x1="12" y1="3" x2="12" y2="15" />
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
