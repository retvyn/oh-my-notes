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

const STROKE_SWATCHES = ['#1f2225', '#246b4f', '#2b6cf6', '#cb0424', '#d9730d', '#7c3aed', '#ffffff'];
const FILL_SWATCHES = ['transparent', '#ecf1fa', '#ecf8f4', '#fef9c3', '#feecef', '#f3e8ff', '#ffedd5'];

function makeSeed(): number {
  return Math.floor(Math.random() * 1_000_000) + 1;
}

function makeId(): string {
  return `el-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

function parseElements(sceneJson: string): { elements: ExcalidrawElement[]; bg: string } {
  try {
    const parsed = JSON.parse(sceneJson);
    const elements = Array.isArray(parsed.elements)
      ? (parsed.elements as ExcalidrawElement[]).filter((e) => !e.isDeleted)
      : [];
    const bg = parsed?.appState?.viewBackgroundColor || '#faf9f5';
    return { elements, bg };
  } catch {
    return { elements: [], bg: '#faf9f5' };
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

  const initial = parseElements(board.sceneJson);
  const [elements, setElements] = useState<ExcalidrawElement[]>(initial.elements);
  const [undoStack, setUndoStack] = useState<ExcalidrawElement[][]>([]);
  const [redoStack, setRedoStack] = useState<ExcalidrawElement[][]>([]);
  const [tool, setTool] = useState<Tool>('pen');
  const [strokeColor, setStrokeColor] = useState(isDark ? '#eceae4' : '#1f2225');
  const [fillColor, setFillColor] = useState('#ecf1fa');
  const [strokeWidth, setStrokeWidth] = useState(2.5);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [camera, setCamera] = useState({ x: 32, y: 32, zoom: 1 });
  const [draftEl, setDraftEl] = useState<ExcalidrawElement | null>(null);

  const dirtyRef = useRef(false);
  const mountedRef = useRef(true);
  const latestBoardIdRef = useRef(board.id);
  const saveTimerRef = useRef<number | null>(null);
  const elementsRef = useRef(elements);
  elementsRef.current = elements;
  latestBoardIdRef.current = board.id;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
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

  useEffect(() => {
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    const p = parseElements(board.sceneJson);
    setElements(p.elements);
    elementsRef.current = p.elements;
    setUndoStack([]);
    setRedoStack([]);
    setSelectedId(null);
    dirtyRef.current = false;
    onSaveStatus('saved');
    const timer = window.setTimeout(() => fitElements(p.elements), 60);
    return () => window.clearTimeout(timer);
  }, [board.id, fitElements]);

  const flushSave = useCallback(async () => {
    if (!dirtyRef.current || board.locked) return;
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    const saveId = board.id;
    dirtyRef.current = false;
    if (mountedRef.current && latestBoardIdRef.current === saveId) {
      onSaveStatus('saving');
    }
    try {
      const sceneJson = JSON.stringify({
        elements: elementsRef.current,
        appState: { viewBackgroundColor: isDark ? '#191c23' : '#faf9f5' },
        files: {},
      });
      const saved = await api.saveBoard(saveId, board.title, sceneJson);
      if (mountedRef.current && latestBoardIdRef.current === saveId) {
        onBoardUpdated(saved);
        onSaveStatus('saved');
      }
    } catch (e) {
      if (mountedRef.current && latestBoardIdRef.current === saveId) {
        dirtyRef.current = true;
        onSaveStatus('unsaved');
      }
      onToast(e instanceof Error ? e.message : String(e));
    }
  }, [board.id, board.title, board.locked, isDark, onBoardUpdated, onSaveStatus, onToast]);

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

      ctx.save();
      ctx.translate(camera.x, camera.y);
      ctx.scale(camera.zoom, camera.zoom);

      const all = draftEl ? [...elements, draftEl] : elements;
      for (const el of all) {
        if (el.isDeleted) continue;
        ctx.save();
        ctx.globalAlpha = (el.opacity ?? 100) / 100;
        const sc = el.strokeColor === '#1f2225' && isDark ? '#eceae4' : el.strokeColor || '#1f2225';
        ctx.strokeStyle = sc;
        ctx.fillStyle = el.backgroundColor || 'transparent';
        ctx.lineWidth = el.strokeWidth || 2;
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';

        const x = el.width >= 0 ? el.x : el.x + el.width;
        const y = el.height >= 0 ? el.y : el.y + el.height;
        const aw = Math.abs(el.width);
        const ah = Math.abs(el.height);

        if (el.type === 'rectangle') {
          drawRoundedRect(ctx, x, y, aw, ah, el.roundness ? 12 : 4);
          if (el.backgroundColor && el.backgroundColor !== 'transparent') ctx.fill();
          ctx.stroke();
        } else if (el.type === 'ellipse') {
          ctx.beginPath();
          ctx.ellipse(x + aw / 2, y + ah / 2, Math.max(1, aw / 2), Math.max(1, ah / 2), 0, 0, Math.PI * 2);
          if (el.backgroundColor && el.backgroundColor !== 'transparent') ctx.fill();
          ctx.stroke();
        } else if (el.type === 'diamond') {
          ctx.beginPath();
          ctx.moveTo(x + aw / 2, y);
          ctx.lineTo(x + aw, y + ah / 2);
          ctx.lineTo(x + aw / 2, y + ah);
          ctx.lineTo(x, y + ah / 2);
          ctx.closePath();
          if (el.backgroundColor && el.backgroundColor !== 'transparent') ctx.fill();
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

    render();
    const ro = new ResizeObserver(render);
    ro.observe(container);
    return () => ro.disconnect();
  }, [elements, draftEl, camera, selectedId, isDark]);

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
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
    setDraftEl(created);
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

    if (draftEl) {
      const dx = world.x - drag.startWorldX;
      const dy = world.y - drag.startWorldY;
      if (draftEl.type === 'freedraw') {
        const pts: [number, number][] = [...(draftEl.points || [[0, 0]]), [dx, dy]];
        setDraftEl({ ...draftEl, points: pts, width: Math.max(draftEl.width, Math.abs(dx)), height: Math.max(draftEl.height, Math.abs(dy)) });
      } else if (draftEl.type === 'line' || draftEl.type === 'arrow') {
        setDraftEl({ ...draftEl, width: dx, height: dy, points: [[0, 0], [dx, dy]] });
      } else {
        setDraftEl({ ...draftEl, width: dx, height: dy });
      }
    }
  };

  const handlePointerUp = () => {
    const drag = dragStateRef.current;
    dragStateRef.current = null;
    if (drag?.movingId && drag.didMove) {
      if (drag.movedSnapshot) {
        setUndoStack((u) => [...u.slice(-28), drag.movedSnapshot!]);
        setRedoStack([]);
      }
      scheduleSave();
    }
    if (draftEl) {
      const valid =
        draftEl.type === 'freedraw'
          ? (draftEl.points?.length || 0) > 2
          : Math.abs(draftEl.width) > 4 || Math.abs(draftEl.height) > 4;
      if (valid) {
        commitElements([...elementsRef.current, draftEl]);
      }
      setDraftEl(null);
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

  return (
    <div ref={containerRef} className="board-shell">
      <canvas
        ref={canvasRef}
        className="board-canvas"
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
      />

      <div className="board-props-bar">
        <div style={{ display: 'flex', alignItems: 'center', gap: 5 }}>
          {STROKE_SWATCHES.map((c) => (
            <button
              key={c}
              type="button"
              className={`swatch-dot ${strokeColor === c ? 'active' : ''}`}
              style={{ background: c, border: '1px solid var(--line-strong)' }}
              aria-label={`Stroke ${c}`}
              onClick={() => setStrokeColor(c)}
            />
          ))}
        </div>
        <span className="dock-sep" />
        <div style={{ display: 'flex', alignItems: 'center', gap: 5 }}>
          {FILL_SWATCHES.map((c) => (
            <button
              key={c}
              type="button"
              className={`swatch-dot ${fillColor === c ? 'active' : ''}`}
              style={{
                background: c === 'transparent' ? 'repeating-linear-gradient(45deg, transparent, transparent 3px, var(--line-strong) 3px, var(--line-strong) 5px)' : c,
                border: '1px solid var(--line-strong)',
              }}
              aria-label={`Fill ${c}`}
              onClick={() => setFillColor(c)}
            />
          ))}
        </div>
        <span className="dock-sep" />
        {[1.8, 3, 5].map((w) => (
          <button
            key={w}
            type="button"
            className={`dock-btn ${strokeWidth === w ? 'active' : ''}`}
            style={{ width: 28, height: 28, minWidth: 28, padding: 0 }}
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

      <div className="board-zoom-pill">
        <button
          type="button"
          className="dock-btn"
          style={{ width: 28, height: 28, minWidth: 28 }}
          onClick={() => setCamera((c) => ({ ...c, zoom: Math.max(0.3, c.zoom - 0.15) }))}
        >
          −
        </button>
        <span style={{ minWidth: 42, textAlign: 'center' }}>{Math.round(camera.zoom * 100)}%</span>
        <button
          type="button"
          className="dock-btn"
          style={{ width: 28, height: 28, minWidth: 28 }}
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

      <div className="board-floating-bar" role="toolbar" aria-label="Whiteboard tools">
        {tools.map((t) => (
          <button
            key={t.id}
            type="button"
            className={`dock-btn ${tool === t.id ? 'active' : ''}`}
            title={t.label}
            aria-label={t.label}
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
          disabled={undoStack.length === 0}
          style={{ opacity: undoStack.length ? 1 : 0.35 }}
          onClick={handleUndo}
        >
          <IconUndo size={16} />
        </button>
        <button
          type="button"
          className="dock-btn"
          disabled={redoStack.length === 0}
          style={{ opacity: redoStack.length ? 1 : 0.35 }}
          onClick={handleRedo}
        >
          <IconRedo size={16} />
        </button>
      </div>
    </div>
  );
};
