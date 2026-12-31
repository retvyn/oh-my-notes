import React, { useCallback, useEffect, useRef, useState } from 'react';
import { api } from '../bridge';
import type { Dict } from '../i18n';
import {
  IconArrowUpRight,
  IconCircle,
  IconCursor,
  IconDiamond,
  IconEraser,
  IconHand,
  IconPen,
  IconRect,
  IconRedo,
  IconSlashLine,
  IconStickyNote,
  IconTrash,
  IconType,
  IconUndo,
} from '../icons';
import type { BoardDto } from '../types';

type Tool = 'select' | 'pan' | 'pen' | 'rect' | 'ellipse' | 'diamond' | 'arrow' | 'line' | 'text' | 'sticky' | 'eraser';

interface ExcalidrawElement {
  id: string;
  type: 'rectangle' | 'ellipse' | 'diamond' | 'arrow' | 'line' | 'freedraw' | 'text';
  x: number;
  y: number;
  width: number;
  height: number;
  angle: number;
  strokeColor: string;
  backgroundColor: string;
  fillStyle: string;
  strokeWidth: number;
  strokeStyle: string;
  roughness: number;
  opacity: number;
  roundness?: { type: number } | null;
  points?: [number, number][];
  endArrowhead?: string | null;
  text?: string;
  originalText?: string;
  fontSize?: number;
  fontFamily?: number;
  textAlign?: string;
  verticalAlign?: string;
  seed: number;
  version: number;
  versionNonce: number;
  isDeleted: boolean;
}

const LIGHT_STROKE_SWATCHES = ['#1f2225', '#246b4f', '#2b6cf6', '#cb0424', '#d9730d', '#7c3aed', '#ffffff'];
const DARK_STROKE_SWATCHES = ['#e8eff8', '#47ba98', '#60a5fa', '#f87171', '#fb923c', '#c084fc', '#1f2225'];
const FILL_SWATCHES = ['transparent', '#ecf1fa', '#ecf8f4', '#fef9c3', '#feecef', '#f3e8ff', '#ffedd5'];

const DARK_FILL_MAP: Record<string, { bg: string; stroke: string }> = {
  '#dbeafe': { bg: '#1b2d47', stroke: '#60a5fa' },
  '#ecf1fa': { bg: '#1b2d47', stroke: '#60a5fa' },
  '#dcfce7': { bg: '#16352c', stroke: '#4ade80' },
  '#ecf8f4': { bg: '#16352c', stroke: '#47ba98' },
  '#fef9c3': { bg: '#372e18', stroke: '#eab308' },
  '#feecef': { bg: '#3a1f28', stroke: '#f87171' },
  '#f3e8ff': { bg: '#2b2042', stroke: '#c084fc' },
  '#ffedd5': { bg: '#3a2618', stroke: '#fb923c' },
};

function isDarkNeutralHex(hex: string): boolean {
  const clean = hex.trim().toLowerCase();
  if (clean === '#000' || clean === '#000000' || clean === '#1f2225' || clean === '#1d1f1c' || clean === '#1e1e1e' || clean === '#422006' || clean === '#3b0764') {
    return true;
  }
  const m = /^#([0-9a-f]{6})$/.exec(clean);
  if (!m) return false;
  const r = parseInt(m[1].slice(0, 2), 16);
  const g = parseInt(m[1].slice(2, 4), 16);
  const b = parseInt(m[1].slice(4, 6), 16);
  const lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
  return lum < 0.24;
}

function makeSeed(): number {
  return Math.floor(Math.random() * 1_000_000) + 1;
}

function makeId(): string {
  return `el-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

function parseScene(sceneJson: string): {
  elements: ExcalidrawElement[];
  appState: Record<string, unknown>;
  files: Record<string, unknown>;
} {
  try {
    const parsed = JSON.parse(sceneJson);
    const elements = Array.isArray(parsed.elements)
      ? (parsed.elements as ExcalidrawElement[]).filter((e) => !e.isDeleted)
      : [];
    const appState =
      parsed?.appState && typeof parsed.appState === 'object' && !Array.isArray(parsed.appState)
        ? (parsed.appState as Record<string, unknown>)
        : { viewBackgroundColor: '#faf9f5' };
    const files =
      parsed?.files && typeof parsed.files === 'object' && !Array.isArray(parsed.files)
        ? (parsed.files as Record<string, unknown>)
        : {};
    return { elements, appState, files };
  } catch {
    return { elements: [], appState: { viewBackgroundColor: '#faf9f5' }, files: {} };
  }
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  const rad = Math.min(r, Math.abs(w) / 2, Math.abs(h) / 2);
  ctx.beginPath();
  ctx.moveTo(x + rad, y);
  ctx.arcTo(x + w, y, x + w, y + h, rad);
  ctx.arcTo(x + w, y + h, x, y + h, rad);
  ctx.arcTo(x, y + h, x, y, rad);
  ctx.arcTo(x, y, x + w, y, rad);
  ctx.closePath();
}

export interface WhiteboardStudioProps {
  board: BoardDto;
  boardSyncNonce?: number;
  dict: Dict;
  isDark: boolean;
  haptics: boolean;
  onSaveStatus: (status: 'saved' | 'saving' | 'unsaved') => void;
  onBoardUpdated: (next: BoardDto) => void;
  onToast: (msg: string) => void;
  onRequestPrompt: (title: string, initial: string, onSubmit: (val: string) => void) => void;
  registerFlush: (fn: () => Promise<void> | void) => void;
  registerCancelPending: (fn: () => void) => void;
}

export const WhiteboardStudio: React.FC<WhiteboardStudioProps> = ({
  board,
  boardSyncNonce = 0,
  dict,
  isDark,
  haptics,
  onSaveStatus,
  onBoardUpdated,
  onToast,
  onRequestPrompt,
  registerFlush,
  registerCancelPending,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);

  const initial = parseScene(board.sceneJson);
  const [elements, setElements] = useState<ExcalidrawElement[]>(initial.elements);
  const [undoStack, setUndoStack] = useState<ExcalidrawElement[][]>([]);
  const [redoStack, setRedoStack] = useState<ExcalidrawElement[][]>([]);
  const [tool, setTool] = useState<Tool>(board.locked ? 'pan' : 'pen');
  const strokeSwatches = isDark ? DARK_STROKE_SWATCHES : LIGHT_STROKE_SWATCHES;
  const [strokeColor, setStrokeColor] = useState(strokeSwatches[0]);
  const [fillColor, setFillColor] = useState('#ecf1fa');
  const [strokeWidth, setStrokeWidth] = useState(3);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [camera, setCamera] = useState({ x: 32, y: 32, zoom: 1 });
  const draftElRef = useRef<ExcalidrawElement | null>(null);
  const renderCanvasRef = useRef<() => void>(() => {});
  const rafDrawRef = useRef<number>(0);
  const sceneMetaRef = useRef<{ appState: Record<string, unknown>; files: Record<string, unknown> }>({
    appState: initial.appState,
    files: initial.files,
  });
  const activePointersRef = useRef<Map<number, { x: number; y: number }>>(new Map());
  const pinchStartRef = useRef<{ dist: number; zoom: number; cx: number; cy: number; camX: number; camY: number } | null>(null);

  useEffect(() => {
    setStrokeColor((prev) => {
      if (isDark && prev === LIGHT_STROKE_SWATCHES[0]) return DARK_STROKE_SWATCHES[0];
      if (!isDark && prev === DARK_STROKE_SWATCHES[0]) return LIGHT_STROKE_SWATCHES[0];
      return prev;
    });
  }, [isDark]);

  const dirtyRef = useRef(false);
  const editVersionRef = useRef(0);
  const mountedRef = useRef(true);
  const prevBoardIdRef = useRef<string | null>(null);
  const latestBoardRef = useRef({ id: board.id, title: board.title, locked: board.locked });
  const saveTimerRef = useRef<number | null>(null);
  const elementsRef = useRef(elements);
  elementsRef.current = elements;
  latestBoardRef.current = { id: board.id, title: board.title, locked: board.locked };

  const scheduleCanvasRedraw = useCallback(() => {
    if (rafDrawRef.current) return;
    rafDrawRef.current = window.requestAnimationFrame(() => {
      rafDrawRef.current = 0;
      renderCanvasRef.current();
    });
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
      if (rafDrawRef.current) window.cancelAnimationFrame(rafDrawRef.current);
    };
  }, []);

  const dragStateRef = useRef<{
    active: boolean;
    startScreenX: number;
    startScreenY: number;
    startWorldX: number;
    startWorldY: number;
    origCamX: number;
    origCamY: number;
    movingId: string | null;
    origElX: number;
    origElY: number;
    movedSnapshot: ExcalidrawElement[] | null;
    didMove: boolean;
  } | null>(null);

  const fitElements = useCallback((list: ExcalidrawElement[]) => {
    const rect = containerRef.current?.getBoundingClientRect();
    if (!rect || list.length === 0) {
      setCamera({ x: 32, y: 32, zoom: 1 });
      return;
    }
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const el of list) {
      minX = Math.min(minX, el.x, el.x + el.width);
      minY = Math.min(minY, el.y, el.y + el.height);
      maxX = Math.max(maxX, el.x, el.x + el.width);
      maxY = Math.max(maxY, el.y, el.y + el.height);
    }
    const contentW = Math.max(120, maxX - minX + 120);
    const contentH = Math.max(120, maxY - minY + 120);
    const zoom = Math.min(1.35, Math.max(0.35, Math.min(rect.width / contentW, rect.height / contentH)));
    const cx = (minX + maxX) / 2;
    const cy = (minY + maxY) / 2;
    setCamera({
      x: rect.width / 2 - cx * zoom,
      y: rect.height / 2 - cy * zoom,
      zoom,
    });
  }, []);

  const flushSave = useCallback(
    async (explicit?: {
      id: string;
      title: string;
      elements: ExcalidrawElement[];
      appState: Record<string, unknown>;
      files: Record<string, unknown>;
    }) => {
      if (!explicit && (!dirtyRef.current || latestBoardRef.current.locked)) return;
      if (saveTimerRef.current) {
        window.clearTimeout(saveTimerRef.current);
        saveTimerRef.current = null;
      }
      const saveId = explicit ? explicit.id : latestBoardRef.current.id;
      const saveTitle = explicit ? explicit.title : latestBoardRef.current.title;
      const saveElements = explicit ? explicit.elements : elementsRef.current;
      const saveAppState = explicit ? explicit.appState : sceneMetaRef.current.appState;
      const saveFiles = explicit ? explicit.files : sceneMetaRef.current.files;
      const snapVersion = explicit ? -1 : editVersionRef.current;
      if (!explicit) dirtyRef.current = false;
      if (mountedRef.current && latestBoardRef.current.id === saveId) {
        onSaveStatus('saving');
      }
      try {
        const sceneJson = JSON.stringify({
          elements: saveElements,
          appState: saveAppState,
          files: saveFiles,
        });
        const saved = await api.saveBoard(saveId, saveTitle, sceneJson);
        if (mountedRef.current && latestBoardRef.current.id === saveId) {
          if (editVersionRef.current === snapVersion) {
            onBoardUpdated(saved);
            onSaveStatus('saved');
          } else {
            dirtyRef.current = true;
            onSaveStatus('unsaved');
            if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
            saveTimerRef.current = window.setTimeout(() => {
              void flushSave();
            }, 600);
          }
        }
      } catch (e) {
        if (mountedRef.current && latestBoardRef.current.id === saveId) {
          dirtyRef.current = true;
          onSaveStatus('unsaved');
        }
        onToast(e instanceof Error ? e.message : String(e));
      }
    },
    [onBoardUpdated, onSaveStatus, onToast]
  );

  useEffect(() => {
    const switched = prevBoardIdRef.current !== null && prevBoardIdRef.current !== board.id;
    if (switched && dirtyRef.current && !latestBoardRef.current.locked && latestBoardRef.current.id === prevBoardIdRef.current) {
      dirtyRef.current = false;
      void flushSave({
        id: latestBoardRef.current.id,
        title: latestBoardRef.current.title,
        elements: elementsRef.current,
        appState: sceneMetaRef.current.appState,
        files: sceneMetaRef.current.files,
      });
    }
    const isInitialOrSwitched = prevBoardIdRef.current !== board.id;
    prevBoardIdRef.current = board.id;
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    const p = parseScene(board.sceneJson);
    sceneMetaRef.current = { appState: p.appState, files: p.files };
    draftElRef.current = null;
    setElements(p.elements);
    elementsRef.current = p.elements;
    setUndoStack([]);
    setRedoStack([]);
    setSelectedId(null);
    if (board.locked) setTool('pan');
    dirtyRef.current = false;
    onSaveStatus('saved');
    if (isInitialOrSwitched) {
      const timer = window.setTimeout(() => fitElements(p.elements), 60);
      return () => window.clearTimeout(timer);
    }
  }, [board.id, board.locked, boardSyncNonce, fitElements]);

  const cancelPendingSave = useCallback(() => {
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    dirtyRef.current = false;
  }, []);

  useEffect(() => {
    registerFlush(() => flushSave());
    registerCancelPending(cancelPendingSave);
  }, [registerFlush, registerCancelPending, flushSave, cancelPendingSave]);

  const scheduleSave = useCallback(() => {
    if (board.locked) return;
    editVersionRef.current += 1;
    dirtyRef.current = true;
    onSaveStatus('unsaved');
    if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
    saveTimerRef.current = window.setTimeout(() => {
      void flushSave();
    }, 600);
  }, [board.locked, flushSave, onSaveStatus]);

  const commitElements = useCallback(
    (next: ExcalidrawElement[]) => {
      setUndoStack((u) => [...u.slice(-28), elementsRef.current]);
      setRedoStack([]);
      setElements(next);
      scheduleSave();
    },
    [scheduleSave]
  );

  const screenToWorld = (clientX: number, clientY: number) => {
    const rect = canvasRef.current?.getBoundingClientRect();
    if (!rect) return { x: 0, y: 0 };
    return {
      x: (clientX - rect.left - camera.x) / camera.zoom,
      y: (clientY - rect.top - camera.y) / camera.zoom,
    };
  };

  const hitTest = (wx: number, wy: number): ExcalidrawElement | null => {
    for (let i = elements.length - 1; i >= 0; i--) {
      const el = elements[i];
      if (el.isDeleted) continue;
      if (el.type === 'freedraw' || el.type === 'line' || el.type === 'arrow') {
        const pts = el.points || [[0, 0], [el.width, el.height]];
        for (const [px, py] of pts) {
          const dx = el.x + px - wx;
          const dy = el.y + py - wy;
          if (dx * dx + dy * dy <= 22 * 22) return el;
        }
      } else {
        const minX = Math.min(el.x, el.x + el.width) - 8;
        const maxX = Math.max(el.x, el.x + el.width) + 8;
        const minY = Math.min(el.y, el.y + el.height) - 8;
        const maxY = Math.max(el.y, el.y + el.height) + 8;
        if (wx >= minX && wx <= maxX && wy >= minY && wy <= maxY) {
          return el;
        }
      }
    }
    return null;
  };

  const fitView = useCallback(() => {
    fitElements(elementsRef.current);
  }, [fitElements]);

  // Render canvas loop
  useEffect(() => {
    const canvas = canvasRef.current;
    const container = containerRef.current;
    if (!canvas || !container) return;

    const render = () => {
      const dpr = window.devicePixelRatio || 1;
      const w = container.clientWidth;
      const h = container.clientHeight;
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
      }
      const ctx = canvas.getContext('2d');
      if (!ctx) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);

      // World-space adaptive dot grid (locks physically to canvas pan & zoom)
      const baseStep = camera.zoom < 0.62 ? 48 : 24;
      const screenStep = baseStep * camera.zoom;
      if (screenStep >= 10) {
        const startX = ((camera.x % screenStep) + screenStep) % screenStep;
        const startY = ((camera.y % screenStep) + screenStep) % screenStep;
        const dotR = Math.max(0.85, Math.min(1.35, 1.05 * Math.sqrt(camera.zoom)));
        ctx.fillStyle = isDark ? 'rgba(204, 218, 240, 0.14)' : 'rgba(29, 32, 27, 0.13)';
        ctx.beginPath();
        for (let gx = startX; gx <= w; gx += screenStep) {
          for (let gy = startY; gy <= h; gy += screenStep) {
            ctx.moveTo(gx + dotR, gy);
            ctx.arc(gx, gy, dotR, 0, Math.PI * 2);
          }
        }
        ctx.fill();
      }

      ctx.save();
      ctx.translate(camera.x, camera.y);
      ctx.scale(camera.zoom, camera.zoom);

      const activeDraft = draftElRef.current;
      const all = activeDraft ? [...elements, activeDraft] : elements;
      for (const el of all) {
        if (el.isDeleted) continue;
        ctx.save();
        ctx.globalAlpha = (el.opacity ?? 100) / 100;
        const rawStroke = el.strokeColor || '#1f2225';
        const rawBg = el.backgroundColor || 'transparent';
        const darkMapped = isDark ? DARK_FILL_MAP[rawBg.toLowerCase()] : undefined;
        let sc = rawStroke;
        if (isDark) {
          if (darkMapped && el.type !== 'text') {
            sc = darkMapped.stroke;
          } else if (isDarkNeutralHex(rawStroke)) {
            sc = '#e8eff8';
          }
        }
        const bg = darkMapped ? darkMapped.bg : rawBg;
        ctx.strokeStyle = sc;
        ctx.fillStyle = bg;
        ctx.lineWidth = el.strokeWidth || 2;
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';

        const x = el.width >= 0 ? el.x : el.x + el.width;
        const y = el.height >= 0 ? el.y : el.y + el.height;
        const aw = Math.abs(el.width);
        const ah = Math.abs(el.height);
        const hasFill = Boolean(bg && bg !== 'transparent');

        if (el.type === 'rectangle') {
          drawRoundedRect(ctx, x, y, aw, ah, el.roundness ? 12 : 4);
          if (hasFill) {
            ctx.save();
            ctx.shadowColor = isDark ? 'rgba(0, 0, 0, 0.34)' : 'rgba(20, 26, 22, 0.08)';
            ctx.shadowBlur = 14;
            ctx.shadowOffsetY = 4;
            ctx.fill();
            ctx.restore();
          }
          ctx.stroke();
        } else if (el.type === 'ellipse') {
          ctx.beginPath();
          ctx.ellipse(x + aw / 2, y + ah / 2, Math.max(1, aw / 2), Math.max(1, ah / 2), 0, 0, Math.PI * 2);
          if (hasFill) {
            ctx.save();
            ctx.shadowColor = isDark ? 'rgba(0, 0, 0, 0.34)' : 'rgba(20, 26, 22, 0.08)';
            ctx.shadowBlur = 14;
            ctx.shadowOffsetY = 4;
            ctx.fill();
            ctx.restore();
          }
          ctx.stroke();
        } else if (el.type === 'diamond') {
          ctx.beginPath();
          ctx.moveTo(x + aw / 2, y);
          ctx.lineTo(x + aw, y + ah / 2);
          ctx.lineTo(x + aw / 2, y + ah);
          ctx.lineTo(x, y + ah / 2);
          ctx.closePath();
          if (hasFill) {
            ctx.save();
            ctx.shadowColor = isDark ? 'rgba(0, 0, 0, 0.34)' : 'rgba(20, 26, 22, 0.08)';
            ctx.shadowBlur = 14;
            ctx.shadowOffsetY = 4;
            ctx.fill();
            ctx.restore();
          }
          ctx.stroke();
        } else if (el.type === 'line' || el.type === 'arrow') {
          const pts = el.points && el.points.length >= 2 ? el.points : [[0, 0], [el.width, el.height]];
          ctx.beginPath();
          ctx.moveTo(el.x + pts[0][0], el.y + pts[0][1]);
          for (let i = 1; i < pts.length; i++) {
            ctx.lineTo(el.x + pts[i][0], el.y + pts[i][1]);
          }
          ctx.stroke();
          if (el.type === 'arrow') {
            const p1 = pts[pts.length - 2];
            const p2 = pts[pts.length - 1];
            const ang = Math.atan2(p2[1] - p1[1], p2[0] - p1[0]);
            const ex = el.x + p2[0];
            const ey = el.y + p2[1];
            const head = 13;
            ctx.beginPath();
            ctx.moveTo(ex, ey);
            ctx.lineTo(ex - head * Math.cos(ang - 0.45), ey - head * Math.sin(ang - 0.45));
            ctx.moveTo(ex, ey);
            ctx.lineTo(ex - head * Math.cos(ang + 0.45), ey - head * Math.sin(ang + 0.45));
            ctx.stroke();
          }
        } else if (el.type === 'freedraw') {
          const pts = el.points || [];
          if (pts.length > 1) {
            ctx.beginPath();
            ctx.moveTo(el.x + pts[0][0], el.y + pts[0][1]);
            for (let i = 1; i < pts.length; i++) {
              ctx.lineTo(el.x + pts[i][0], el.y + pts[i][1]);
            }
            ctx.stroke();
          }
        } else if (el.type === 'text') {
          const fs = el.fontSize || 20;
          ctx.font = `600 ${fs}px -apple-system, "PingFang SC", sans-serif`;
          ctx.fillStyle = sc;
          ctx.textBaseline = 'top';
          const lines = (el.text || el.originalText || '').split('\n');
          lines.forEach((ln, idx) => {
            ctx.fillText(ln, el.x, el.y + idx * fs * 1.3);
          });
        }

        if (el.id === selectedId) {
          ctx.strokeStyle = '#2b6cf6';
          ctx.lineWidth = 1.5 / camera.zoom;
          ctx.setLineDash([5 / camera.zoom, 4 / camera.zoom]);
          ctx.strokeRect(x - 6, y - 6, aw + 12, ah + 12);
        }
        ctx.restore();
      }
      ctx.restore();
    };

    renderCanvasRef.current = render;
    render();
    const ro = new ResizeObserver(render);
    ro.observe(container);
    return () => ro.disconnect();
  }, [elements, camera, selectedId, isDark]);

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic pointer events in tests
    }
    activePointersRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (activePointersRef.current.size === 2) {
      const activeDrag = dragStateRef.current;
      if (activeDrag?.movingId && activeDrag.didMove) {
        if (activeDrag.movedSnapshot) {
          setUndoStack((u) => [...u.slice(-28), activeDrag.movedSnapshot!]);
          setRedoStack([]);
        }
        scheduleSave();
      }
      const pendingDraft = draftElRef.current;
      if (pendingDraft) {
        const valid =
          pendingDraft.type === 'freedraw'
            ? (pendingDraft.points?.length || 0) > 2
            : Math.abs(pendingDraft.width) > 4 || Math.abs(pendingDraft.height) > 4;
        draftElRef.current = null;
        if (valid) {
          commitElements([...elementsRef.current, pendingDraft]);
        } else {
          scheduleCanvasRedraw();
        }
      }
      const [p1, p2] = Array.from(activePointersRef.current.values());
      const dist = Math.hypot(p2.x - p1.x, p2.y - p1.y);
      const rect = canvasRef.current?.getBoundingClientRect();
      pinchStartRef.current = {
        dist: Math.max(10, dist),
        zoom: camera.zoom,
        cx: (p1.x + p2.x) / 2 - (rect?.left ?? 0),
        cy: (p1.y + p2.y) / 2 - (rect?.top ?? 0),
        camX: camera.x,
        camY: camera.y,
      };
      dragStateRef.current = null;
      return;
    }
    const world = screenToWorld(e.clientX, e.clientY);

    if (board.locked && tool !== 'pan') {
      dragStateRef.current = {
        active: true,
        startScreenX: e.clientX,
        startScreenY: e.clientY,
        startWorldX: world.x,
        startWorldY: world.y,
        origCamX: camera.x,
        origCamY: camera.y,
        movingId: null,
        origElX: 0,
        origElY: 0,
        movedSnapshot: null,
        didMove: false,
      };
      return;
    }

    if (tool === 'text' || tool === 'sticky') {
      const promptLabel = tool === 'sticky' ? dict.stickyPrompt : dict.textPrompt;
      onRequestPrompt(promptLabel, '', (val) => {
        const clean = val.trim();
        if (!clean) return;
        if (tool === 'sticky') {
          const rectEl: ExcalidrawElement = {
            id: makeId(),
            type: 'rectangle',
            x: world.x - 95,
            y: world.y - 60,
            width: 196,
            height: 124,
            angle: 0,
            strokeColor: '#ca8a04',
            backgroundColor: '#fef9c3',
            fillStyle: 'solid',
            strokeWidth: 1.5,
            strokeStyle: 'solid',
            roughness: 1,
            opacity: 100,
            roundness: { type: 3 },
            seed: makeSeed(),
            version: 1,
            versionNonce: makeSeed(),
            isDeleted: false,
          };
          const txtEl: ExcalidrawElement = {
            id: makeId(),
            type: 'text',
            x: world.x - 80,
            y: world.y - 42,
            width: 164,
            height: 88,
            angle: 0,
            strokeColor: '#1f2225',
            backgroundColor: 'transparent',
            fillStyle: 'solid',
            strokeWidth: 1,
            strokeStyle: 'solid',
            roughness: 0,
            opacity: 100,
            text: clean,
            originalText: clean,
            fontSize: 18,
            fontFamily: 1,
            textAlign: 'left',
            verticalAlign: 'top',
            seed: makeSeed(),
            version: 1,
            versionNonce: makeSeed(),
            isDeleted: false,
          };
          commitElements([...elementsRef.current, rectEl, txtEl]);
        } else {
          const txtEl: ExcalidrawElement = {
            id: makeId(),
            type: 'text',
            x: world.x,
            y: world.y,
            width: Math.max(80, clean.length * 13),
            height: 28,
            angle: 0,
            strokeColor,
            backgroundColor: 'transparent',
            fillStyle: 'solid',
            strokeWidth: 1,
            strokeStyle: 'solid',
            roughness: 0,
            opacity: 100,
            text: clean,
            originalText: clean,
            fontSize: 20,
            fontFamily: 1,
            textAlign: 'left',
            verticalAlign: 'top',
            seed: makeSeed(),
            version: 1,
            versionNonce: makeSeed(),
            isDeleted: false,
          };
          commitElements([...elementsRef.current, txtEl]);
        }
        if (haptics) void api.haptic('light');
      });
      return;
    }

    if (tool === 'eraser') {
      const hit = hitTest(world.x, world.y);
      if (hit) {
        commitElements(elements.filter((item) => item.id !== hit.id));
        if (selectedId === hit.id) setSelectedId(null);
        if (haptics) void api.haptic('light');
      }
      return;
    }

    if (tool === 'pan') {
      dragStateRef.current = {
        active: true,
        startScreenX: e.clientX,
        startScreenY: e.clientY,
        startWorldX: world.x,
        startWorldY: world.y,
        origCamX: camera.x,
        origCamY: camera.y,
        movingId: null,
        origElX: 0,
        origElY: 0,
        movedSnapshot: null,
        didMove: false,
      };
      return;
    }

    if (tool === 'select') {
      const hit = hitTest(world.x, world.y);
      setSelectedId(hit ? hit.id : null);
      dragStateRef.current = {
        active: true,
        startScreenX: e.clientX,
        startScreenY: e.clientY,
        startWorldX: world.x,
        startWorldY: world.y,
        origCamX: camera.x,
        origCamY: camera.y,
        movingId: hit ? hit.id : null,
        origElX: hit ? hit.x : 0,
        origElY: hit ? hit.y : 0,
        movedSnapshot: hit ? elementsRef.current : null,
        didMove: false,
      };
      return;
    }

    // Drawing tools
    const typeMap: Record<string, ExcalidrawElement['type']> = {
      pen: 'freedraw',
      rect: 'rectangle',
      ellipse: 'ellipse',
      diamond: 'diamond',
      arrow: 'arrow',
      line: 'line',
    };
    const nextType = typeMap[tool] || 'freedraw';
    const created: ExcalidrawElement = {
      id: makeId(),
      type: nextType,
      x: world.x,
      y: world.y,
      width: 0,
      height: 0,
      angle: 0,
      strokeColor,
      backgroundColor: nextType === 'rectangle' || nextType === 'ellipse' || nextType === 'diamond' ? fillColor : 'transparent',
      fillStyle: 'solid',
      strokeWidth,
      strokeStyle: 'solid',
      roughness: 1,
      opacity: 100,
      roundness: nextType === 'rectangle' ? { type: 3 } : null,
      points: nextType === 'freedraw' || nextType === 'line' || nextType === 'arrow' ? [[0, 0]] : undefined,
      endArrowhead: nextType === 'arrow' ? 'arrow' : null,
      seed: makeSeed(),
      version: 1,
      versionNonce: makeSeed(),
      isDeleted: false,
    };
    draftElRef.current = created;
    scheduleCanvasRedraw();
    dragStateRef.current = {
      active: true,
      startScreenX: e.clientX,
      startScreenY: e.clientY,
      startWorldX: world.x,
      startWorldY: world.y,
      origCamX: camera.x,
      origCamY: camera.y,
      movingId: null,
      origElX: world.x,
      origElY: world.y,
      movedSnapshot: null,
      didMove: false,
    };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (activePointersRef.current.has(e.pointerId)) {
      activePointersRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    }
    if (activePointersRef.current.size === 2 && pinchStartRef.current) {
      const [p1, p2] = Array.from(activePointersRef.current.values());
      const dist = Math.hypot(p2.x - p1.x, p2.y - p1.y);
      const ps = pinchStartRef.current;
      const nextZoom = Math.min(2.5, Math.max(0.3, ps.zoom * (dist / ps.dist)));
      const rect = canvasRef.current?.getBoundingClientRect();
      const curCx = (p1.x + p2.x) / 2 - (rect?.left ?? 0);
      const curCy = (p1.y + p2.y) / 2 - (rect?.top ?? 0);
      const worldX = (ps.cx - ps.camX) / ps.zoom;
      const worldY = (ps.cy - ps.camY) / ps.zoom;
      setCamera({
        x: curCx - worldX * nextZoom,
        y: curCy - worldY * nextZoom,
        zoom: nextZoom,
      });
      return;
    }
    const drag = dragStateRef.current;
    if (!drag || !drag.active) return;

    if (board.locked || tool === 'pan' || (tool === 'select' && !drag.movingId)) {
      setCamera((c) => ({
        ...c,
        x: drag.origCamX + (e.clientX - drag.startScreenX),
        y: drag.origCamY + (e.clientY - drag.startScreenY),
      }));
      return;
    }

    const world = screenToWorld(e.clientX, e.clientY);
    if (tool === 'select' && drag.movingId) {
      const dx = world.x - drag.startWorldX;
      const dy = world.y - drag.startWorldY;
      if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
        drag.didMove = true;
      }
      setElements((prev) =>
        prev.map((el) =>
          el.id === drag.movingId
            ? { ...el, x: drag.origElX + dx, y: drag.origElY + dy, version: el.version + 1 }
            : el
        )
      );
      return;
    }

    const activeDraft = draftElRef.current;
    if (activeDraft) {
      const dx = world.x - drag.startWorldX;
      const dy = world.y - drag.startWorldY;
      if (activeDraft.type === 'freedraw') {
        const pts: [number, number][] = activeDraft.points || [[0, 0]];
        pts.push([dx, dy]);
        activeDraft.points = pts;
        activeDraft.width = Math.max(activeDraft.width, Math.abs(dx));
        activeDraft.height = Math.max(activeDraft.height, Math.abs(dy));
      } else if (activeDraft.type === 'line' || activeDraft.type === 'arrow') {
        activeDraft.width = dx;
        activeDraft.height = dy;
        activeDraft.points = [[0, 0], [dx, dy]];
      } else {
        activeDraft.width = dx;
        activeDraft.height = dy;
      }
      scheduleCanvasRedraw();
    }
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    activePointersRef.current.delete(e.pointerId);
    if (activePointersRef.current.size < 2) {
      pinchStartRef.current = null;
    }
    const drag = dragStateRef.current;
    dragStateRef.current = null;
    if (drag?.movingId && drag.didMove) {
      if (drag.movedSnapshot) {
        setUndoStack((u) => [...u.slice(-28), drag.movedSnapshot!]);
        setRedoStack([]);
      }
      scheduleSave();
    }
    const finishedDraft = draftElRef.current;
    if (finishedDraft) {
      draftElRef.current = null;
      const valid =
        finishedDraft.type === 'freedraw'
          ? (finishedDraft.points?.length || 0) > 2
          : Math.abs(finishedDraft.width) > 4 || Math.abs(finishedDraft.height) > 4;
      if (valid) {
        commitElements([...elementsRef.current, finishedDraft]);
      } else {
        scheduleCanvasRedraw();
      }
    }
  };

  const handleUndo = () => {
    if (undoStack.length === 0) return;
    const prev = undoStack[undoStack.length - 1];
    setRedoStack((r) => [...r, elements]);
    setUndoStack((u) => u.slice(0, -1));
    setElements(prev);
    scheduleSave();
  };

  const handleRedo = () => {
    if (redoStack.length === 0) return;
    const next = redoStack[redoStack.length - 1];
    setUndoStack((u) => [...u, elements]);
    setRedoStack((r) => r.slice(0, -1));
    setElements(next);
    scheduleSave();
  };

  const tools: { id: Tool; label: string; icon: React.ReactNode }[] = [
    { id: 'select', label: dict.boardSelect, icon: <IconCursor size={17} /> },
    { id: 'pan', label: dict.boardPan, icon: <IconHand size={17} /> },
    { id: 'pen', label: dict.boardPen, icon: <IconPen size={17} /> },
    { id: 'rect', label: dict.boardRect, icon: <IconRect size={17} /> },
    { id: 'ellipse', label: dict.boardEllipse, icon: <IconCircle size={17} /> },
    { id: 'diamond', label: dict.boardDiamond, icon: <IconDiamond size={17} /> },
    { id: 'arrow', label: dict.boardArrow, icon: <IconArrowUpRight size={17} /> },
    { id: 'line', label: dict.boardLine, icon: <IconSlashLine size={17} /> },
    { id: 'text', label: dict.boardText, icon: <IconType size={17} /> },
    { id: 'sticky', label: dict.boardSticky, icon: <IconStickyNote size={17} /> },
    { id: 'eraser', label: dict.boardEraser, icon: <IconEraser size={17} /> },
  ];

  const handleWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    const rect = canvasRef.current?.getBoundingClientRect();
    if (!rect) return;
    if (e.ctrlKey || e.metaKey) {
      const factor = Math.exp(-e.deltaY * 0.005);
      const mx = e.clientX - rect.left;
      const my = e.clientY - rect.top;
      setCamera((c) => {
        const nextZoom = Math.min(2.5, Math.max(0.3, c.zoom * factor));
        const wx = (mx - c.x) / c.zoom;
        const wy = (my - c.y) / c.zoom;
        return { x: mx - wx * nextZoom, y: my - wy * nextZoom, zoom: nextZoom };
      });
    } else {
      setCamera((c) => ({ ...c, x: c.x - e.deltaX, y: c.y - e.deltaY }));
    }
  };

  return (
    <div ref={containerRef} className="board-shell">
      <canvas
        ref={canvasRef}
        className="board-canvas"
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
        onWheel={handleWheel}
      />

      {!board.locked && (
      <div className="board-props-bar">
        <div className="board-swatch-group">
          {strokeSwatches.map((c) => (
            <button
              key={c}
              type="button"
              className={`swatch-dot ${strokeColor === c ? 'active' : ''} ${c === '#ffffff' || c === '#1f2225' ? 'is-edge' : ''}`}
              style={{ background: c }}
              aria-label={`Stroke ${c}`}
              aria-pressed={strokeColor === c}
              onClick={() => setStrokeColor(c)}
            />
          ))}
        </div>
        <span className="dock-sep" />
        <div className="board-swatch-group">
          {FILL_SWATCHES.map((c) => {
            const swatchBg =
              c === 'transparent'
                ? 'repeating-linear-gradient(45deg, transparent, transparent 3px, var(--line-strong) 3px, var(--line-strong) 5px)'
                : isDark && DARK_FILL_MAP[c.toLowerCase()]
                ? DARK_FILL_MAP[c.toLowerCase()].bg
                : c;
            return (
              <button
                key={c}
                type="button"
                className={`swatch-dot ${fillColor === c ? 'active' : ''} is-edge`}
                style={{ background: swatchBg }}
                aria-label={`Fill ${c}`}
                aria-pressed={fillColor === c}
                onClick={() => setFillColor(c)}
              />
            );
          })}
        </div>
        <span className="dock-sep" />
        {[1.8, 3, 5].map((w) => (
          <button
            key={w}
            type="button"
            className={`dock-btn ${strokeWidth === w ? 'active' : ''}`}
            style={{ width: 28, height: 28, minWidth: 28, padding: 0 }}
            aria-label={`Stroke width ${w}`}
            aria-pressed={strokeWidth === w}
            onClick={() => setStrokeWidth(w)}
          >
            <span style={{ width: w * 2.4, height: w * 2.4, borderRadius: '50%', background: 'currentColor' }} />
          </button>
        ))}
        {selectedId && (
          <>
            <span className="dock-sep" />
            <button
              type="button"
              className="pill-btn danger"
              style={{ height: 28, fontSize: 12, padding: '0 10px' }}
              onClick={() => {
                commitElements(elements.filter((el) => el.id !== selectedId));
                setSelectedId(null);
              }}
            >
              <IconTrash size={13} /> {dict.delete}
            </button>
          </>
        )}
      </div>
      )}

      <div className="board-zoom-pill">
        <button
          type="button"
          className="dock-btn"
          style={{ width: 28, height: 28, minWidth: 28 }}
          aria-label="Zoom out"
          onClick={() => setCamera((c) => ({ ...c, zoom: Math.max(0.3, c.zoom - 0.15) }))}
        >
          −
        </button>
        <span style={{ minWidth: 42, textAlign: 'center' }}>{Math.round(camera.zoom * 100)}%</span>
        <button
          type="button"
          className="dock-btn"
          style={{ width: 28, height: 28, minWidth: 28 }}
          aria-label="Zoom in"
          onClick={() => setCamera((c) => ({ ...c, zoom: Math.min(2.5, c.zoom + 0.15) }))}
        >
          +
        </button>
        <button
          type="button"
          className="pill-btn subtle"
          style={{ height: 26, padding: '0 8px', fontSize: 11.5 }}
          onClick={fitView}
        >
          {dict.boardFit}
        </button>
      </div>

      {!board.locked && (
      <div className="board-floating-bar" role="toolbar" aria-label="Whiteboard tools">
        {tools.map((t) => (
          <button
            key={t.id}
            type="button"
            className={`dock-btn ${tool === t.id ? 'active' : ''}`}
            title={t.label}
            aria-label={t.label}
            aria-pressed={tool === t.id}
            onClick={() => {
              setTool(t.id);
              if (haptics) void api.haptic('tick');
            }}
          >
            {t.icon}
          </button>
        ))}
        <span className="dock-sep" />
        <button
          type="button"
          className="dock-btn"
          aria-label="Undo"
          disabled={undoStack.length === 0}
          style={{ opacity: undoStack.length ? 1 : 0.35 }}
          onClick={handleUndo}
        >
          <IconUndo size={16} />
        </button>
        <button
          type="button"
          className="dock-btn"
          aria-label="Redo"
          disabled={redoStack.length === 0}
          style={{ opacity: redoStack.length ? 1 : 0.35 }}
          onClick={handleRedo}
        >
          <IconRedo size={16} />
        </button>
      </div>
      )}
    </div>
  );
};
