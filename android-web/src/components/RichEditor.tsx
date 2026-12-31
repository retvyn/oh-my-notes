import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { api } from '../bridge';
import { CALLOUT_COLORS, COVER_SERIES, DOC_ICONS, HIGHLIGHT_COLORS, INK_COLORS } from '../covers';
import type { Dict } from '../i18n';
import {
  IconArrowDown,
  IconArrowUp,
  IconCallout,
  IconCheck,
  IconClose,
  IconCode,
  IconCopy,
  IconDivider,
  IconHeading1,
  IconHeading2,
  IconHeading3,
  IconImage,
  IconKeyboardHide,
  IconLink,
  IconList,
  IconOrderedList,
  IconPalette,
  IconParagraph,
  IconPlus,
  IconQuote,
  IconRedo,
  IconSearch,
  IconSparkle,
  IconTable,
  IconTodo,
  IconTrash,
  IconUndo,
} from '../icons';
import type { CoverDto, RichBlockDto, RichDocumentDto, RichRunDto } from '../types';
import {
  cloneBlocks,
  createBlock,
  domToRuns,
  runsPlainText,
  runsToHtml,
  sanitizeColorToken,
  sanitizeLinkHref,
  sanitizeSvg,
} from './RichTextUtils';
import { SegmentedControl } from './SegmentedControl';
import { ModalShell } from './StudioModals';
import { useBackHandler } from '../motion/backStack';

const CODE_LANGS = [
  'Plain Text',
  'Mermaid',
  'Rust',
  'TypeScript',
  'JavaScript',
  'Kotlin',
  'Python',
  'SQL',
  'Bash',
  'JSON',
  'HTML',
  'CSS',
  'Markdown',
];

interface EditableSpanProps {
  runs: RichRunDto[];
  syncVersion?: number;
  placeholder?: string;
  className?: string;
  readOnly?: boolean;
  onChange: (nextRuns: RichRunDto[]) => void;
  onFocus?: () => void;
  onEnter?: () => void;
  onBackspaceEmpty?: () => void;
  onSlashTrigger?: () => void;
  autoFocus?: boolean;
  elRef?: (el: HTMLDivElement | null) => void;
}

const EditableSpan: React.FC<EditableSpanProps> = ({
  runs,
  syncVersion = 0,
  placeholder,
  className,
  readOnly,
  onChange,
  onFocus,
  onEnter,
  onBackspaceEmpty,
  onSlashTrigger,
  autoFocus,
  elRef,
}) => {
  const localRef = useRef<HTMLDivElement | null>(null);
  const lastHtmlRef = useRef<string>('');
  const lastSyncRef = useRef<number>(syncVersion);
  const composingRef = useRef<boolean>(false);
  const desiredHtml = useMemo(() => runsToHtml(runs), [runs]);

  useEffect(() => {
    const el = localRef.current;
    if (!el) return;
    const forced = syncVersion !== lastSyncRef.current;
    if (forced) {
      lastSyncRef.current = syncVersion;
      el.innerHTML = desiredHtml;
      lastHtmlRef.current = desiredHtml;
      return;
    }
    if (desiredHtml !== lastHtmlRef.current && document.activeElement !== el) {
      el.innerHTML = desiredHtml;
      lastHtmlRef.current = desiredHtml;
    } else if (!el.innerHTML && desiredHtml) {
      el.innerHTML = desiredHtml;
      lastHtmlRef.current = desiredHtml;
    }
  }, [desiredHtml, syncVersion]);

  useEffect(() => {
    const el = localRef.current;
    if (!el) return;
    el.innerHTML = desiredHtml;
    lastHtmlRef.current = desiredHtml;
    if (autoFocus) {
      el.focus();
      try {
        const range = document.createRange();
        range.selectNodeContents(el);
        range.collapse(false);
        const sel = window.getSelection();
        sel?.removeAllRanges();
        sel?.addRange(range);
      } catch {
        // ignore selection error
      }
    }
  }, []);

  const handleInput = () => {
    if (composingRef.current) return;
    const el = localRef.current;
    if (!el) return;
    const nextRuns = domToRuns(el);
    lastHtmlRef.current = runsToHtml(nextRuns);
    onChange(nextRuns);
    const plain = el.textContent || '';
    if (plain === '/' && onSlashTrigger) {
      onSlashTrigger();
    }
  };

  const handleCompositionStart = () => {
    composingRef.current = true;
  };

  const handleCompositionEnd = () => {
    composingRef.current = false;
    handleInput();
  };

  const handlePaste = (e: React.ClipboardEvent<HTMLDivElement>) => {
    if (readOnly) return;
    e.preventDefault();
    const text = e.clipboardData?.getData('text/plain') ?? '';
    if (!text) return;
    let inserted = false;
    try {
      inserted = document.execCommand('insertText', false, text);
    } catch {
      inserted = false;
    }
    if (!inserted) {
      const sel = window.getSelection();
      if (sel && sel.rangeCount > 0) {
        const range = sel.getRangeAt(0);
        range.deleteContents();
        const node = document.createTextNode(text);
        range.insertNode(node);
        range.setStartAfter(node);
        range.collapse(true);
        sel.removeAllRanges();
        sel.addRange(range);
      }
      handleInput();
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (composingRef.current || e.nativeEvent.isComposing) return;
    if (e.key === 'Enter' && !e.shiftKey && onEnter) {
      e.preventDefault();
      onEnter();
      return;
    }
    if (e.key === 'Backspace' && onBackspaceEmpty) {
      const el = localRef.current;
      if (el && (el.textContent || '').length === 0) {
        e.preventDefault();
        onBackspaceEmpty();
      }
    }
  };

  return (
    <div
      ref={(node) => {
        localRef.current = node;
        if (elRef) elRef(node);
      }}
      className={`rich-editable ${className || ''}`}
      contentEditable={!readOnly}
      suppressContentEditableWarning
      data-placeholder={placeholder || ''}
      onInput={handleInput}
      onCompositionStart={handleCompositionStart}
      onCompositionEnd={handleCompositionEnd}
      onPaste={handlePaste}
      onFocus={onFocus}
      onKeyDown={handleKeyDown}
    />
  );
};

interface MermaidBlockViewProps {
  source: string;
  isDark: boolean;
  dict: Dict;
  readOnly?: boolean;
  onChangeSource: (next: string) => void;
}

function selectCodeLineOnDoubleClick(e: React.MouseEvent<HTMLTextAreaElement>) {
  const el = e.currentTarget;
  const val = el.value;
  if (!val.includes('\n')) return;
  const caret = el.selectionStart ?? 0;
  const lineStart = caret === 0 ? 0 : val.lastIndexOf('\n', caret - 1) + 1;
  const nextNl = val.indexOf('\n', caret);
  let lineEnd = nextNl === -1 ? val.length : nextNl;
  if (lineEnd > lineStart && val[lineEnd - 1] === '\r') {
    lineEnd -= 1;
  }
  e.preventDefault();
  el.setSelectionRange(lineStart, lineEnd);
}

const MermaidBlockView: React.FC<MermaidBlockViewProps> = ({
  source,
  isDark,
  dict,
  readOnly,
  onChangeSource,
}) => {
  const [mode, setMode] = useState<'diagram' | 'code'>('diagram');
  const [svg, setSvg] = useState<string>('');
  const [err, setErr] = useState<string | null>(null);
  const [loading, setLoading] = useState<boolean>(false);

  useEffect(() => {
    let alive = true;
    if (!source.trim()) {
      setSvg('');
      setErr(null);
      setLoading(false);
      return;
    }
    setLoading(true);
    const timer = window.setTimeout(() => {
      api
        .renderMermaid(source, isDark, 680)
        .then((res) => {
          if (!alive) return;
          const clean = sanitizeSvg(res.svg);
          setSvg(clean);
          setErr(clean ? null : 'Unable to render diagram');
          setLoading(false);
        })
        .catch((e) => {
          if (!alive) return;
          setSvg('');
          setErr(e instanceof Error ? e.message : String(e));
          setLoading(false);
        });
    }, 180);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [source, isDark]);

  return (
    <div className="block-code-card">
      <div className="block-code-header">
        <span style={{ fontWeight: 650, color: 'var(--accent)', display: 'inline-flex', alignItems: 'center', gap: 5 }}>
          <IconSparkle size={14} /> Mermaid
        </span>
        <SegmentedControl<'diagram' | 'code'>
          value={mode}
          onChange={setMode}
          size="sm"
          options={[
            { value: 'diagram', label: dict.diagramMode },
            { value: 'code', label: dict.codeMode },
          ]}
        />
      </div>
      {mode === 'diagram' ? (
        <div className="mermaid-stage">
          {svg ? (
            <div dangerouslySetInnerHTML={{ __html: svg }} style={{ width: '100%', textAlign: 'center' }} />
          ) : err ? (
            <div style={{ color: 'var(--danger)', fontSize: 13, padding: 8 }}>{err}</div>
          ) : loading ? (
            <div style={{ color: 'var(--ink-muted)', fontSize: 13 }}>Rendering diagram…</div>
          ) : (
            <div style={{ color: 'var(--ink-muted)', fontSize: 13 }}>Empty diagram</div>
          )}
        </div>
      ) : (
        <textarea
          className="code-textarea"
          value={source}
          readOnly={readOnly}
          onDoubleClick={selectCodeLineOnDoubleClick}
          onChange={(e) => onChangeSource(e.target.value)}
          rows={Math.max(4, source.split('\n').length)}
          spellCheck={false}
        />
      )}
    </div>
  );
};

export interface RichEditorProps {
  doc: RichDocumentDto;
  docSyncNonce: number;
  findToggleNonce?: number;
  dict: Dict;
  isDark: boolean;
  haptics: boolean;
  autoSave: boolean;
  remoteImages?: boolean;
  railCollapsed: boolean;
  inspectorOpen: boolean;
  onDocUpdated: (next: RichDocumentDto) => void;
  onOpenDoc?: (id: string) => void;
  onSaveStatus: (status: 'saved' | 'saving' | 'unsaved') => void;
  onToast: (msg: string) => void;
  onRequestPrompt: (title: string, initial: string, onSubmit: (val: string) => void) => void;
  registerFlush: (fn: () => Promise<void> | void) => void;
  registerCancelPending: (fn: () => void) => void;
}

function isRemoteHttpUrl(url: string | null | undefined): boolean {
  return Boolean(url && /^https?:\/\//i.test(url.trim()));
}

const SCROLL_STORAGE_KEY = 'omn_android_doc_scroll';
const SCROLL_STORAGE_MAX = 200;

function loadScrollMap(): Record<string, number> {
  try {
    const raw = window.localStorage.getItem(SCROLL_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
    const out: Record<string, number> = {};
    for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof v === 'number' && Number.isFinite(v) && v > 0) {
        out[k] = v;
      }
    }
    return out;
  } catch {
    return {};
  }
}

function readSavedScroll(docId: string): number {
  const map = loadScrollMap();
  const top = map[docId];
  return typeof top === 'number' && Number.isFinite(top) && top > 0 ? top : 0;
}

function writeSavedScroll(docId: string, top: number): void {
  if (!docId) return;
  try {
    const map = loadScrollMap();
    delete map[docId];
    if (Number.isFinite(top) && top > 1) {
      map[docId] = Math.round(top);
    }
    const keys = Object.keys(map);
    if (keys.length > SCROLL_STORAGE_MAX) {
      for (const oldKey of keys.slice(0, keys.length - SCROLL_STORAGE_MAX)) {
        delete map[oldKey];
      }
    }
    window.localStorage.setItem(SCROLL_STORAGE_KEY, JSON.stringify(map));
  } catch {
    // ignore storage quota / privacy errors
  }
}

export const RichEditor: React.FC<RichEditorProps> = ({
  doc,
  docSyncNonce,
  findToggleNonce = 0,
  dict,
  isDark,
  haptics,
  autoSave,
  remoteImages = true,
  railCollapsed,
  inspectorOpen,
  onDocUpdated,
  onOpenDoc,
  onSaveStatus,
  onToast,
  onRequestPrompt,
  registerFlush,
  registerCancelPending,
}) => {
  const [title, setTitle] = useState(doc.title);
  const [icon, setIcon] = useState<string | null>(doc.icon);
  const [cover, setCover] = useState<CoverDto | null>(doc.cover);
  const [blocks, setBlocks] = useState<RichBlockDto[]>(doc.blocks.length ? doc.blocks : [createBlock('text')]);
  const [focusedBlockId, setFocusedBlockId] = useState<string | null>(null);
  const [sourceMode, setSourceMode] = useState(false);
  const [sourceText, setSourceText] = useState(doc.markdownBody);

  const [showCoverPicker, setShowCoverPicker] = useState(false);
  const [showIconPicker, setShowIconPicker] = useState(false);
  const [showInsertSheet, setShowInsertSheet] = useState(false);
  const [showTurnInto, setShowTurnInto] = useState(false);
  const [showColorSheet, setShowColorSheet] = useState(false);
  const [showFindBar, setShowFindBar] = useState(false);
  const [findQuery, setFindQuery] = useState('');
  const [lightboxUrl, setLightboxUrl] = useState<string | null>(null);
  const [repositioningCover, setRepositioningCover] = useState(false);
  const [coverMenuOpen, setCoverMenuOpen] = useState(false);

  const prevFindNonceRef = useRef(findToggleNonce);
  useEffect(() => {
    if (findToggleNonce !== prevFindNonceRef.current) {
      prevFindNonceRef.current = findToggleNonce;
      setShowFindBar((v) => !v);
    }
  }, [findToggleNonce]);

  useBackHandler(Boolean(lightboxUrl), () => setLightboxUrl(null));
  useBackHandler(showFindBar && !lightboxUrl, () => {
    setShowFindBar(false);
    setFindQuery('');
  });

  const [undoStack, setUndoStack] = useState<RichBlockDto[][]>([]);
  const [redoStack, setRedoStack] = useState<RichBlockDto[][]>([]);
  const [justAddedId, setJustAddedId] = useState<string | null>(null);
  const [domSyncVersion, setDomSyncVersion] = useState(0);

  const dirtyRef = useRef(false);
  const editVersionRef = useRef(0);
  const mountedRef = useRef(true);
  const saveTimerRef = useRef<number | null>(null);
  const scrollTimerRef = useRef<number | null>(null);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const prevDocIdRef = useRef<string | null>(null);
  const restoringScrollRef = useRef(false);
  const slashTriggerBlockIdRef = useRef<string | null>(null);
  const latestRef = useRef({
    id: doc.id,
    title,
    icon,
    cover,
    blocks,
    sourceMode,
    sourceText,
    markdown: doc.markdown,
    readOnly: doc.readOnly,
  });
  const editableRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const activeEditableRef = useRef<{ el: HTMLDivElement; commit: (runs: RichRunDto[]) => void } | null>(null);
  const titleRef = useRef<HTMLTextAreaElement | null>(null);

  latestRef.current = {
    id: doc.id,
    title,
    icon,
    cover,
    blocks,
    sourceMode,
    sourceText,
    markdown: doc.markdown,
    readOnly: doc.readOnly,
  };

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (scrollTimerRef.current) {
        window.clearTimeout(scrollTimerRef.current);
        scrollTimerRef.current = null;
      }
      if (scrollRef.current && latestRef.current.id) {
        writeSavedScroll(latestRef.current.id, scrollRef.current.scrollTop);
      }
    };
  }, []);

  const flushSave = useCallback(async (explicitSnap?: typeof latestRef.current) => {
    const snap = explicitSnap ?? latestRef.current;
    if (!explicitSnap && (!dirtyRef.current || snap.readOnly)) return;
    if (explicitSnap && snap.readOnly) return;
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    const snapVersion = explicitSnap ? -1 : editVersionRef.current;
    if (!explicitSnap) {
      dirtyRef.current = false;
    }
    if (mountedRef.current && latestRef.current.id === snap.id) {
      onSaveStatus('saving');
    }
    const safeTitle = snap.title.trim() || dict.untitled;
    try {
      if (snap.sourceMode && snap.markdown) {
        const saved = await api.saveDocumentMarkdown(snap.id, safeTitle, snap.sourceText);
        const nextDoc =
          saved && Array.isArray(saved.backlinks) && Array.isArray(saved.tags)
            ? saved
            : await api.loadRichDocument(snap.id);
        if (mountedRef.current && latestRef.current.id === snap.id) {
          if (editVersionRef.current === snapVersion) {
            setTitle(nextDoc.title);
            setBlocks(nextDoc.blocks.length ? nextDoc.blocks : [createBlock('text')]);
            setDomSyncVersion((v) => v + 1);
            onDocUpdated(nextDoc);
            onSaveStatus('saved');
          } else {
            dirtyRef.current = true;
            onSaveStatus('unsaved');
            if (autoSave) {
              if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
              saveTimerRef.current = window.setTimeout(() => {
                void flushSave();
              }, 650);
            }
          }
        }
      } else {
        const saved = await api.saveRichDocument({
          id: snap.id,
          title: safeTitle,
          icon: snap.icon,
          cover: snap.cover,
          blocks: snap.blocks,
        });
        if (mountedRef.current && latestRef.current.id === snap.id) {
          if (editVersionRef.current === snapVersion) {
            const mergedExternally =
              saved.blocks.length !== snap.blocks.length ||
              saved.blocks.some(
                (sb, i) =>
                  sb.kind !== snap.blocks[i]?.kind ||
                  runsPlainText(sb.runs) !== runsPlainText(snap.blocks[i]?.runs || [])
              );
            if (mergedExternally) {
              setBlocks(saved.blocks.length ? saved.blocks : [createBlock('text')]);
              setDomSyncVersion((v) => v + 1);
            }
            onDocUpdated(saved);
            onSaveStatus('saved');
          } else {
            dirtyRef.current = true;
            onSaveStatus('unsaved');
            if (autoSave) {
              if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
              saveTimerRef.current = window.setTimeout(() => {
                void flushSave();
              }, 650);
            }
          }
        }
      }
    } catch (e) {
      if (mountedRef.current && latestRef.current.id === snap.id) {
        dirtyRef.current = true;
        onSaveStatus('unsaved');
      }
      onToast(e instanceof Error ? e.message : String(e));
    }
  }, [autoSave, dict.untitled, onDocUpdated, onSaveStatus, onToast]);

  useEffect(() => {
    const switchedDoc = prevDocIdRef.current !== null && prevDocIdRef.current !== doc.id;
    if (switchedDoc) {
      if (dirtyRef.current && !latestRef.current.readOnly && latestRef.current.id === prevDocIdRef.current) {
        const prevSnap = { ...latestRef.current, blocks: cloneBlocks(latestRef.current.blocks) };
        dirtyRef.current = false;
        void flushSave(prevSnap);
      }
      if (prevDocIdRef.current && scrollRef.current) {
        writeSavedScroll(prevDocIdRef.current, scrollRef.current.scrollTop);
      }
    }
    const isInitialOrSwitched = prevDocIdRef.current !== doc.id;
    prevDocIdRef.current = doc.id;
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    setTitle(doc.title);
    setIcon(doc.icon);
    setCover(doc.cover);
    setBlocks(doc.blocks.length ? doc.blocks : [createBlock('text')]);
    setSourceText(doc.markdownBody);
    setSourceMode(false);
    setUndoStack([]);
    setRedoStack([]);
    setFocusedBlockId(null);
    activeEditableRef.current = null;
    slashTriggerBlockIdRef.current = null;
    if (isInitialOrSwitched) {
      setShowCoverPicker(false);
      setShowIconPicker(false);
      setShowInsertSheet(false);
      setShowTurnInto(false);
      setShowColorSheet(false);
      setShowFindBar(false);
      setFindQuery('');
      setLightboxUrl(null);
      setRepositioningCover(false);
    }
    setDomSyncVersion((v) => v + 1);
    dirtyRef.current = false;
    onSaveStatus('saved');
    if (isInitialOrSwitched) {
      const targetTop = readSavedScroll(doc.id);
      restoringScrollRef.current = true;
      if (scrollRef.current) {
        scrollRef.current.scrollTop = targetTop;
      }
      const raf = window.requestAnimationFrame(() => {
        if (scrollRef.current && latestRef.current.id === doc.id) {
          scrollRef.current.scrollTop = targetTop;
        }
        restoringScrollRef.current = false;
      });
      return () => {
        window.cancelAnimationFrame(raf);
        restoringScrollRef.current = false;
      };
    }
  }, [doc.id, docSyncNonce]);

  const handleWorkspaceScroll = useCallback(() => {
    if (restoringScrollRef.current) return;
    const id = latestRef.current.id;
    const top = scrollRef.current?.scrollTop ?? 0;
    if (scrollTimerRef.current) {
      window.clearTimeout(scrollTimerRef.current);
    }
    scrollTimerRef.current = window.setTimeout(() => {
      scrollTimerRef.current = null;
      if (latestRef.current.id === id) {
        writeSavedScroll(id, top);
      }
    }, 250);
  }, []);

  useEffect(() => {
    const el = titleRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight}px`;
  }, [title]);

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
    if (doc.readOnly) return;
    editVersionRef.current += 1;
    dirtyRef.current = true;
    onSaveStatus('unsaved');
    if (!autoSave) return;
    if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
    saveTimerRef.current = window.setTimeout(() => {
      void flushSave();
    }, 650);
  }, [autoSave, doc.readOnly, flushSave, onSaveStatus]);

  useEffect(() => {
    return () => {
      if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
    };
  }, []);

  const pushHistory = useCallback((prev: RichBlockDto[]) => {
    setUndoStack((s) => [...s.slice(-30), cloneBlocks(prev)]);
    setRedoStack([]);
  }, []);

  const commitBlocks = useCallback(
    (updater: (prev: RichBlockDto[]) => RichBlockDto[], recordUndo = true) => {
      setBlocks((prev) => {
        if (recordUndo) pushHistory(prev);
        const next = updater(prev);
        return next.length > 0 ? next : [createBlock('text')];
      });
      scheduleSave();
    },
    [pushHistory, scheduleSave]
  );

  const handleUndo = () => {
    if (undoStack.length === 0) return;
    const prev = undoStack[undoStack.length - 1];
    setRedoStack((r) => [...r, cloneBlocks(blocks)]);
    setUndoStack((u) => u.slice(0, -1));
    setBlocks(prev);
    setDomSyncVersion((v) => v + 1);
    scheduleSave();
    if (haptics) void api.haptic('tick');
  };

  const handleRedo = () => {
    if (redoStack.length === 0) return;
    const next = redoStack[redoStack.length - 1];
    setUndoStack((u) => [...u, cloneBlocks(blocks)]);
    setRedoStack((r) => r.slice(0, -1));
    setBlocks(next);
    setDomSyncVersion((v) => v + 1);
    scheduleSave();
    if (haptics) void api.haptic('tick');
  };

  const updateBlock = useCallback(
    (id: string, patch: Partial<RichBlockDto>, recordUndo = false) => {
      commitBlocks(
        (prev) => prev.map((b) => (b.id === id ? { ...b, ...patch } : b)),
        recordUndo
      );
    },
    [commitBlocks]
  );

  const insertBlockAfter = useCallback(
    (afterId: string | null, kind: string, extra: Partial<RichBlockDto> = {}) => {
      const nb = createBlock(kind, extra);
      setJustAddedId(nb.id);
      setFocusedBlockId(nb.id);
      commitBlocks((prev) => {
        if (!afterId) return [...prev, nb];
        const idx = prev.findIndex((b) => b.id === afterId);
        if (idx < 0) return [...prev, nb];
        const copy = [...prev];
        copy.splice(idx + 1, 0, nb);
        return copy;
      }, true);
      if (haptics) void api.haptic('light');
      return nb;
    },
    [commitBlocks, haptics]
  );

  const removeBlock = useCallback(
    (id: string) => {
      commitBlocks((prev) => {
        if (prev.length <= 1) return [createBlock('text')];
        const idx = prev.findIndex((b) => b.id === id);
        if (idx > 0) setFocusedBlockId(prev[idx - 1].id);
        return prev.filter((b) => b.id !== id);
      }, true);
      if (haptics) void api.haptic('light');
    },
    [commitBlocks, haptics]
  );

  const moveFocusedBlock = (dir: -1 | 1) => {
    if (!focusedBlockId) return;
    commitBlocks((prev) => {
      const idx = prev.findIndex((b) => b.id === focusedBlockId);
      const target = idx + dir;
      if (idx < 0 || target < 0 || target >= prev.length) return prev;
      const copy = [...prev];
      const [item] = copy.splice(idx, 1);
      copy.splice(target, 0, item);
      return copy;
    }, true);
    if (haptics) void api.haptic('tick');
  };

  const turnFocusedBlockInto = (newKind: string, level?: number) => {
    if (!focusedBlockId) {
      insertBlockAfter(null, newKind, level ? { level } : {});
      setShowTurnInto(false);
      return;
    }
    commitBlocks((prev) =>
      prev.map((b) => {
        if (b.id !== focusedBlockId) return b;
        const plainRuns =
          b.runs.length > 0
            ? b.runs
            : b.children.length > 0
            ? b.children[0].runs
            : [];
        if (newKind === 'callout') {
          return createBlock('callout', {
            id: b.id,
            comments: b.comments,
            children: [createBlock('text', { runs: plainRuns })],
          });
        }
        if (newKind === 'quote') {
          return createBlock('quote', {
            id: b.id,
            comments: b.comments,
            children: [createBlock('text', { runs: plainRuns })],
          });
        }
        if (newKind === 'code') {
          return createBlock('code', {
            id: b.id,
            comments: b.comments,
            runs: [{ text: runsPlainText(plainRuns), marks: {} }],
            lang: 'Plain Text',
          });
        }
        return {
          ...b,
          kind: newKind,
          level: newKind === 'heading' ? level || 2 : undefined,
          done: newKind === 'todo' ? false : undefined,
          runs: plainRuns,
          children: [],
        };
      })
    );
    setDomSyncVersion((v) => v + 1);
    setShowTurnInto(false);
    if (haptics) void api.haptic('light');
  };

  const getActiveEditable = (): { el: HTMLDivElement; commit: (runs: RichRunDto[]) => void } | null => {
    if (activeEditableRef.current && document.contains(activeEditableRef.current.el)) {
      return activeEditableRef.current;
    }
    if (focusedBlockId) {
      const el = editableRefs.current.get(focusedBlockId);
      if (el) {
        const bid = focusedBlockId;
        return { el, commit: (runs) => updateBlock(bid, { runs }, false) };
      }
    }
    return null;
  };

  const syncActiveEditable = () => {
    const active = getActiveEditable();
    if (!active) return;
    active.commit(domToRuns(active.el));
  };

  const applyInlineCommand = (cmd: 'bold' | 'italic' | 'underline' | 'strikeThrough' | 'code' | 'link') => {
    const active = getActiveEditable();
    const hostEl = active?.el ?? null;
    if (cmd === 'code') {
      const sel = window.getSelection();
      if (!sel || sel.rangeCount === 0 || sel.isCollapsed) return;
      const range = sel.getRangeAt(0);
      if (!hostEl || !hostEl.contains(range.commonAncestorContainer)) return;
      const ancestorEl =
        range.commonAncestorContainer.nodeType === Node.ELEMENT_NODE
          ? (range.commonAncestorContainer as Element)
          : range.commonAncestorContainer.parentElement;
      const existingCode = ancestorEl?.closest('code');
      if (existingCode && hostEl.contains(existingCode)) {
        const txt = document.createTextNode(existingCode.textContent || '');
        existingCode.parentNode?.replaceChild(txt, existingCode);
        syncActiveEditable();
        return;
      }
      const codeEl = document.createElement('code');
      codeEl.textContent = range.toString();
      range.deleteContents();
      range.insertNode(codeEl);
      syncActiveEditable();
      return;
    }
    if (cmd === 'link') {
      const savedActive = active;
      const sel = window.getSelection();
      let savedRange: Range | null = null;
      if (sel && sel.rangeCount > 0) {
        const currentRange = sel.getRangeAt(0);
        if (hostEl && hostEl.contains(currentRange.commonAncestorContainer)) {
          savedRange = currentRange.cloneRange();
        }
      }
      onRequestPrompt(dict.linkPrompt, 'https://', (url) => {
        const safe = sanitizeLinkHref(url);
        if (!safe) {
          if (url.trim()) onToast(dict.invalidLinkToast);
          return;
        }
        if (savedActive && document.contains(savedActive.el) && savedRange && savedActive.el.contains(savedRange.commonAncestorContainer)) {
          savedActive.el.focus();
          const aEl = document.createElement('a');
          aEl.setAttribute('href', safe);
          aEl.setAttribute('data-href', safe);
          if (savedRange.collapsed) {
            aEl.textContent = safe;
            savedRange.insertNode(aEl);
          } else {
            const frag = savedRange.extractContents();
            aEl.appendChild(frag);
            savedRange.insertNode(aEl);
          }
          const nextSel = window.getSelection();
          if (nextSel) {
            const after = document.createRange();
            after.setStartAfter(aEl);
            after.collapse(true);
            nextSel.removeAllRanges();
            nextSel.addRange(after);
          }
          savedActive.commit(domToRuns(savedActive.el));
          return;
        }
        const selNow = window.getSelection();
        if (hostEl && selNow && selNow.rangeCount > 0 && hostEl.contains(selNow.getRangeAt(0).commonAncestorContainer)) {
          document.execCommand('createLink', false, safe);
          syncActiveEditable();
        }
      });
      return;
    }
    const sel = window.getSelection();
    if (!hostEl || !sel || sel.rangeCount === 0 || !hostEl.contains(sel.getRangeAt(0).commonAncestorContainer)) {
      return;
    }
    document.execCommand(cmd, false);
    syncActiveEditable();
    if (haptics) void api.haptic('tick');
  };

  const applySpanColor = (kind: 'tc' | 'bg', colorKey: string) => {
    const active = getActiveEditable();
    const hostEl = active?.el ?? null;
    const sel = window.getSelection();
    if (!hostEl || !sel || sel.rangeCount === 0 || sel.isCollapsed) {
      setShowColorSheet(false);
      return;
    }
    const range = sel.getRangeAt(0);
    if (!hostEl.contains(range.commonAncestorContainer)) {
      setShowColorSheet(false);
      return;
    }
    if (!colorKey) {
      const attr = kind === 'tc' ? 'data-tc' : 'data-bg';
      const ancestorEl =
        range.commonAncestorContainer.nodeType === Node.ELEMENT_NODE
          ? (range.commonAncestorContainer as Element)
          : range.commonAncestorContainer.parentElement;
      let cur = ancestorEl?.closest(`span[${attr}]`) as HTMLElement | null;
      while (cur && hostEl.contains(cur)) {
        cur.removeAttribute(attr);
        if (kind === 'tc') cur.style.color = '';
        else {
          cur.style.background = '';
          cur.style.borderRadius = '';
          cur.style.padding = '';
        }
        cur = cur.parentElement?.closest(`span[${attr}]`) as HTMLElement | null;
      }
      const frag = range.extractContents();
      frag.querySelectorAll(`span[${attr}]`).forEach((node) => {
        const el = node as HTMLElement;
        el.removeAttribute(attr);
        if (kind === 'tc') el.style.color = '';
        else {
          el.style.background = '';
          el.style.borderRadius = '';
          el.style.padding = '';
        }
      });
      range.insertNode(frag);
      syncActiveEditable();
      setShowColorSheet(false);
      return;
    }
    const span = document.createElement('span');
    if (kind === 'tc') {
      span.setAttribute('data-tc', colorKey);
      span.style.color = `var(--c-${colorKey})`;
    }
    if (kind === 'bg') {
      span.setAttribute('data-bg', colorKey);
      span.style.background = `var(--hl-${colorKey})`;
      span.style.borderRadius = '4px';
      span.style.padding = '0 2px';
    }
    span.textContent = range.toString();
    range.deleteContents();
    range.insertNode(span);
    syncActiveEditable();
    setShowColorSheet(false);
  };

  const handleApplyPresetCover = async (name: string) => {
    const targetId = doc.id;
    setShowCoverPicker(false);
    try {
      const imported = await api.importPresetCover(name);
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      const nextCover: CoverDto = {
        src: imported.relPath,
        x: 0,
        y: 0,
        resolvedUrl: imported.url,
      };
      setCover(nextCover);
      const saved = await api.updateDocumentMeta({ id: targetId, coverSrc: imported.relPath, coverX: 0, coverY: 0 });
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      onDocUpdated(saved);
      if (haptics) void api.haptic('light');
    } catch {
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      const nextCover: CoverDto = {
        src: `preset:${name}`,
        x: 0,
        y: 0,
        resolvedUrl: name.startsWith('studio-') ? `/canvases/${name}.webp` : `/covers/${name}.jpg`,
      };
      setCover(nextCover);
      scheduleSave();
    }
  };

  const handlePickCoverPhoto = async () => {
    const targetId = doc.id;
    setShowCoverPicker(false);
    try {
      const saved = await api.pickImage();
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      const nextCover: CoverDto = { src: saved.relPath, x: 0, y: 0, resolvedUrl: saved.url };
      setCover(nextCover);
      const savedMeta = await api.updateDocumentMeta({ id: targetId, coverSrc: saved.relPath, coverX: 0, coverY: 0 });
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      onDocUpdated(savedMeta);
      if (haptics) void api.haptic('confirm');
    } catch (e) {
      if (mountedRef.current && e instanceof Error && !e.message.includes('cancelled')) {
        onToast(e.message);
      }
    }
  };

  const handleInsertPhotoBlock = async () => {
    const targetId = doc.id;
    const anchorBlockId = focusedBlockId;
    setShowInsertSheet(false);
    try {
      const saved = await api.pickImage();
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      insertBlockAfter(anchorBlockId, 'image', {
        src: saved.relPath,
        srcKind: 'src',
        resolvedUrl: saved.url,
        caption: '',
      });
      if (haptics) void api.haptic('confirm');
    } catch (e) {
      if (mountedRef.current && e instanceof Error && !e.message.includes('cancelled')) {
        onToast(e.message);
      }
    }
  };

  const handleSelectDocIcon = async (emoji: string | null) => {
    const targetId = doc.id;
    setIcon(emoji);
    setShowIconPicker(false);
    try {
      const saved = emoji
        ? await api.updateDocumentMeta({ id: targetId, icon: emoji })
        : await api.updateDocumentMeta({ id: targetId, clearIcon: true });
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      onDocUpdated(saved);
      if (haptics) void api.haptic('tick');
    } catch {
      if (mountedRef.current && latestRef.current.id === targetId) scheduleSave();
    }
  };

  const toggleSourceMode = async () => {
    const targetId = doc.id;
    if (!sourceMode) {
      await flushSave();
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      try {
        const md = await api.exportMarkdown(targetId);
        if (!mountedRef.current || latestRef.current.id !== targetId) return;
        setSourceText(md);
      } catch {
        if (!mountedRef.current || latestRef.current.id !== targetId) return;
        setSourceText(doc.markdownBody);
      }
      setSourceMode(true);
    } else {
      if (doc.markdown && dirtyRef.current) {
        await flushSave();
      }
      if (!mountedRef.current || latestRef.current.id !== targetId) return;
      setSourceMode(false);
    }
  };

  const findMatches = useMemo(() => {
    const q = findQuery.trim().toLowerCase();
    if (!q) return new Set<string>();
    const ids = new Set<string>();
    for (const b of blocks) {
      const text =
        runsPlainText(b.runs) +
        ' ' +
        b.children.map((c) => runsPlainText(c.runs)).join(' ');
      if (text.toLowerCase().includes(q)) ids.add(b.id);
    }
    return ids;
  }, [blocks, findQuery]);

  const presetName = cover?.src?.startsWith('preset:') ? cover.src.slice(7) : null;
  const coverUrl =
    cover?.resolvedUrl ||
    (presetName ? (presetName.startsWith('studio-') ? `/canvases/${presetName}.webp` : `/covers/${presetName}.jpg`) : null);
  const coverPosY = Math.round(50 + (cover?.y || 0) * 100);

  const renderBlock = (b: RichBlockDto, index: number) => {
    const isFocused = focusedBlockId === b.id;
    const isFindHit = findMatches.has(b.id);
    const orderedNum =
      b.kind === 'ordered'
        ? (() => {
            let n = 1;
            for (let i = index - 1; i >= 0; i--) {
              if (blocks[i].kind === 'ordered') n++;
              else break;
            }
            return n;
          })()
        : 1;

    const commonProps = {
      readOnly: doc.readOnly,
      syncVersion: domSyncVersion,
      autoFocus: justAddedId === b.id,
      onFocus: () => {
        setFocusedBlockId(b.id);
        const el = editableRefs.current.get(b.id);
        if (el) {
          activeEditableRef.current = {
            el,
            commit: (runs) => updateBlock(b.id, { runs }, false),
          };
        }
      },
      onEnter: () => {
        const nextKind =
          b.kind === 'bullet' || b.kind === 'ordered' || b.kind === 'todo' ? b.kind : 'text';
        insertBlockAfter(b.id, nextKind);
      },
      onBackspaceEmpty: () => {
        if (b.kind !== 'text') {
          updateBlock(b.id, { kind: 'text', level: undefined, done: undefined }, true);
        } else {
          removeBlock(b.id);
        }
      },
      onSlashTrigger: () => {
        slashTriggerBlockIdRef.current = b.id;
        setFocusedBlockId(b.id);
        setShowInsertSheet(true);
      },
      elRef: (el: HTMLDivElement | null) => {
        if (el) editableRefs.current.set(b.id, el);
        else editableRefs.current.delete(b.id);
      },
    };

    return (
      <div
        key={b.id}
        id={`block-${b.id}`}
        className={`block-row ${isFocused ? 'focused' : ''}`}
        style={isFindHit ? { background: 'var(--hl-light-yellow)', borderRadius: 8 } : undefined}
        onClick={() => setFocusedBlockId(b.id)}
      >
        {b.kind === 'text' && (
          <EditableSpan
            {...commonProps}
            runs={b.runs}
            placeholder={index === 0 ? "Write something, or type '/' to insert…" : ''}
            onChange={(runs) => updateBlock(b.id, { runs })}
          />
        )}

        {b.kind === 'heading' && (
          <EditableSpan
            {...commonProps}
            runs={b.runs}
            className={b.level === 1 ? 'block-h1' : b.level === 2 ? 'block-h2' : 'block-h3'}
            placeholder={`Heading ${b.level || 2}`}
            onChange={(runs) => updateBlock(b.id, { runs })}
          />
        )}

        {b.kind === 'bullet' && (
          <div className="block-list-wrap">
            <span className="block-bullet-dot" />
            <div style={{ flex: 1, minWidth: 0 }}>
              <EditableSpan
                {...commonProps}
                runs={b.runs}
                placeholder="List item"
                onChange={(runs) => updateBlock(b.id, { runs })}
              />
            </div>
          </div>
        )}

        {b.kind === 'ordered' && (
          <div className="block-list-wrap">
            <span className="block-order-num">{orderedNum}.</span>
            <div style={{ flex: 1, minWidth: 0 }}>
              <EditableSpan
                {...commonProps}
                runs={b.runs}
                placeholder="List item"
                onChange={(runs) => updateBlock(b.id, { runs })}
              />
            </div>
          </div>
        )}

        {b.kind === 'todo' && (
          <div className="block-list-wrap">
            <button
              type="button"
              className={`block-todo-box ${b.done ? 'checked' : ''}`}
              aria-label="Toggle task"
              disabled={doc.readOnly}
              onClick={(e) => {
                e.stopPropagation();
                if (doc.readOnly) return;
                updateBlock(b.id, { done: !b.done }, true);
                if (haptics) void api.haptic('light');
              }}
            >
              {b.done && <IconCheck size={13} strokeWidth={2.8} />}
            </button>
            <div style={{ flex: 1, minWidth: 0 }}>
              <EditableSpan
                {...commonProps}
                runs={b.runs}
                className={b.done ? 'block-todo-done' : ''}
                placeholder="To-do"
                onChange={(runs) => updateBlock(b.id, { runs })}
              />
            </div>
          </div>
        )}

        {b.kind === 'quote' && (
          <div className="block-quote">
            {(b.children.length > 0 ? b.children : [createBlock('text', { runs: b.runs })]).map(
              (child, ci) => {
                const quoteChildren = b.children.length > 0 ? b.children : [child];
                const commitQuote = (runs: RichRunDto[]) => {
                  const nextChildren = quoteChildren.map((c, idx) => (idx === ci ? { ...c, runs } : c));
                  updateBlock(b.id, { children: nextChildren });
                };
                return (
                  <EditableSpan
                    key={child.id}
                    runs={child.runs}
                    syncVersion={domSyncVersion}
                    readOnly={doc.readOnly}
                    placeholder="Quote"
                    elRef={(el) => {
                      const key = `${b.id}:q:${ci}`;
                      if (el) editableRefs.current.set(key, el);
                      else editableRefs.current.delete(key);
                    }}
                    onFocus={() => {
                      setFocusedBlockId(b.id);
                      const el = editableRefs.current.get(`${b.id}:q:${ci}`);
                      if (el) activeEditableRef.current = { el, commit: commitQuote };
                    }}
                    onChange={commitQuote}
                  />
                );
              }
            )}
          </div>
        )}

        {b.kind === 'callout' && (() => {
          const bgKey = sanitizeColorToken(b.bg) || 'light-blue';
          const borderKey = sanitizeColorToken(b.border) || 'blue';
          const bgVar = `var(--callout-${bgKey.startsWith('light-') ? bgKey : `light-${bgKey}`}, var(--callout-light-blue))`;
          const bdVar = `var(--border-${borderKey}, var(--border-blue))`;
          const childList = b.children.length > 0 ? b.children : [createBlock('text', { runs: b.runs })];
          return (
            <div className="block-callout" style={{ background: bgVar, borderColor: bdVar }}>
              <button
                type="button"
                className="callout-emoji-btn"
                aria-label="Change callout icon"
                disabled={doc.readOnly}
                onClick={(e) => {
                  e.stopPropagation();
                  if (doc.readOnly) return;
                  const emojis = ['💡', '🌿', '📌', '⚡', '⚠️', '🎯', '📝', '✨'];
                  const next = emojis[(emojis.indexOf(b.emoji || '💡') + 1) % emojis.length];
                  updateBlock(b.id, { emoji: next }, true);
                  if (haptics) void api.haptic('tick');
                }}
              >
                {b.emoji || '💡'}
              </button>
              <div className="callout-body">
                {childList.map((child, ci) => {
                  const commitCallout = (runs: RichRunDto[]) => {
                    const nextChildren = childList.map((c, idx) => (idx === ci ? { ...c, runs } : c));
                    updateBlock(b.id, { children: nextChildren });
                  };
                  return (
                    <EditableSpan
                      key={child.id}
                      runs={child.runs}
                      syncVersion={domSyncVersion}
                      readOnly={doc.readOnly}
                      placeholder="Callout note…"
                      elRef={(el) => {
                        const key = `${b.id}:c:${ci}`;
                        if (el) editableRefs.current.set(key, el);
                        else editableRefs.current.delete(key);
                      }}
                      onFocus={() => {
                        setFocusedBlockId(b.id);
                        const el = editableRefs.current.get(`${b.id}:c:${ci}`);
                        if (el) activeEditableRef.current = { el, commit: commitCallout };
                      }}
                      onChange={commitCallout}
                    />
                  );
                })}
                {isFocused && !doc.readOnly && (
                  <div className="callout-palette-row">
                    {CALLOUT_COLORS.map((c) => (
                      <button
                        key={c.key}
                        type="button"
                        className={`swatch-dot ${bgKey === c.key ? 'active' : ''}`}
                        style={{ background: c.dot }}
                        aria-label={c.label}
                        onClick={(e) => {
                          e.stopPropagation();
                          updateBlock(b.id, { bg: c.key, border: c.border }, true);
                        }}
                      />
                    ))}
                  </div>
                )}
              </div>
            </div>
          );
        })()}

        {b.kind === 'code' &&
          (b.lang?.toLowerCase() === 'mermaid' ? (
            <MermaidBlockView
              source={runsPlainText(b.runs)}
              isDark={isDark}
              dict={dict}
              readOnly={doc.readOnly}
              onChangeSource={(txt) => updateBlock(b.id, { runs: [{ text: txt, marks: {} }] })}
            />
          ) : (
            <div className="block-code-card">
              <div className="block-code-header">
                <select
                  className="code-lang-select"
                  value={b.lang || 'Plain Text'}
                  disabled={doc.readOnly}
                  onChange={(e) => updateBlock(b.id, { lang: e.target.value }, true)}
                >
                  {CODE_LANGS.map((l) => (
                    <option key={l} value={l}>
                      {l}
                    </option>
                  ))}
                </select>
                <button
                  type="button"
                  className="pill-btn subtle"
                  style={{ height: 26, padding: '0 9px', fontSize: 12 }}
                  onClick={() => {
                    void api.copyText(runsPlainText(b.runs));
                    onToast(dict.copiedToast);
                  }}
                >
                  <IconCopy size={13} /> {dict.copyLabel}
                </button>
              </div>
              <textarea
                className="code-textarea"
                value={runsPlainText(b.runs)}
                readOnly={doc.readOnly}
                spellCheck={false}
                rows={Math.max(3, runsPlainText(b.runs).split('\n').length)}
                onDoubleClick={selectCodeLineOnDoubleClick}
                onChange={(e) => updateBlock(b.id, { runs: [{ text: e.target.value, marks: {} }] })}
              />
            </div>
          ))}

        {b.kind === 'divider' && <hr className="block-divider" />}

        {b.kind === 'image' && (
          <div className="block-image-card">
            {b.resolvedUrl && (remoteImages || !isRemoteHttpUrl(b.resolvedUrl)) ? (
              <img
                src={b.resolvedUrl}
                alt={b.caption || 'Image'}
                onClick={(e) => {
                  e.stopPropagation();
                  setLightboxUrl(b.resolvedUrl || null);
                }}
              />
            ) : (
              <div style={{ padding: 24, color: 'var(--ink-muted)', fontSize: 13 }}>
                {b.resolvedUrl && !remoteImages && isRemoteHttpUrl(b.resolvedUrl)
                  ? `${dict.remoteImagesLabel}: Off (${b.src || b.resolvedUrl})`
                  : `Image unavailable (${b.src})`}
              </div>
            )}
            <input
              className="block-image-caption"
              value={b.caption || ''}
              readOnly={doc.readOnly}
              placeholder="Add caption…"
              onChange={(e) => updateBlock(b.id, { caption: e.target.value })}
            />
          </div>
        )}

        {b.kind === 'table' && b.table && (
          <div className="block-table-wrap">
            <table className="rich-table">
              <tbody>
                {b.table.rows.map((row, ri) => (
                  <tr key={ri}>
                    {row.map((cell, ci) => {
                      if (cell.covered) return null;
                      const isHeader = ri < (b.table?.headerRows || 0);
                      const CellTag = isHeader ? 'th' : 'td';
                      const firstBlock = cell.blocks[0] || createBlock('text');
                      const cellKey = `${b.id}:t:${ri}:${ci}`;
                      const commitCell = (runs: RichRunDto[]) => {
                        if (!b.table) return;
                        const nextRows = b.table.rows.map((r, rIdx) =>
                          rIdx !== ri
                            ? r
                            : r.map((c, cIdx) =>
                                cIdx !== ci
                                  ? c
                                  : {
                                      ...c,
                                      blocks: [{ ...firstBlock, runs }, ...c.blocks.slice(1)],
                                    }
                              )
                        );
                        updateBlock(b.id, { table: { ...b.table, rows: nextRows } });
                      };
                      return (
                        <CellTag key={ci} colSpan={cell.colspan || 1} rowSpan={cell.rowspan || 1}>
                          <EditableSpan
                            runs={firstBlock.runs}
                            syncVersion={domSyncVersion}
                            readOnly={doc.readOnly}
                            elRef={(el) => {
                              if (el) editableRefs.current.set(cellKey, el);
                              else editableRefs.current.delete(cellKey);
                            }}
                            onFocus={() => {
                              setFocusedBlockId(b.id);
                              const el = editableRefs.current.get(cellKey);
                              if (el) activeEditableRef.current = { el, commit: commitCell };
                            }}
                            onChange={commitCell}
                          />
                        </CellTag>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
            {!doc.readOnly && (
              <div className="table-mini-controls">
                <button
                  type="button"
                  className="pill-btn subtle"
                  style={{ height: 26, fontSize: 11.5, padding: '0 9px' }}
                  onClick={() => {
                    if (!b.table) return;
                    const cols = b.table.rows[0]?.length || 2;
                    const newRow = Array.from({ length: cols }, () => ({
                      blocks: [createBlock('text')],
                      colspan: 1,
                      rowspan: 1,
                      covered: false,
                    }));
                    updateBlock(b.id, { table: { ...b.table, rows: [...b.table.rows, newRow] } }, true);
                  }}
                >
                  {dict.addRow}
                </button>
                <button
                  type="button"
                  className="pill-btn subtle"
                  style={{ height: 26, fontSize: 11.5, padding: '0 9px' }}
                  onClick={() => {
                    if (!b.table) return;
                    const nextRows = b.table.rows.map((r) => [
                      ...r,
                      { blocks: [createBlock('text')], colspan: 1, rowspan: 1, covered: false },
                    ]);
                    updateBlock(
                      b.id,
                      {
                        table: {
                          ...b.table,
                          colWidths: [...b.table.colWidths, 140],
                          rows: nextRows,
                        },
                      },
                      true
                    );
                  }}
                >
                  {dict.addCol}
                </button>
                {b.table.rows.length > 1 && (
                  <button
                    type="button"
                    className="pill-btn subtle"
                    style={{ height: 26, fontSize: 11.5, padding: '0 9px' }}
                    onClick={() => {
                      if (!b.table || b.table.rows.length <= 1) return;
                      updateBlock(
                        b.id,
                        { table: { ...b.table, rows: b.table.rows.slice(0, -1) } },
                        true
                      );
                    }}
                  >
                    {dict.delRow}
                  </button>
                )}
              </div>
            )}
          </div>
        )}

        {b.kind === 'grid' && (
          <div className="block-grid-cols">
            {b.children.map((col, ci) => (
              <div key={col.id || ci} className="block-grid-col" style={{ flex: col.ratio || 1 }}>
                {col.children.map((cb) => (
                  <div key={cb.id} style={{ marginBottom: 4 }}>
                    {cb.kind === 'image' && cb.resolvedUrl && (remoteImages || !isRemoteHttpUrl(cb.resolvedUrl)) ? (
                      <img
                        src={cb.resolvedUrl}
                        alt={cb.caption || ''}
                        style={{ width: '100%', borderRadius: 8 }}
                        onClick={() => setLightboxUrl(cb.resolvedUrl || null)}
                      />
                    ) : cb.kind === 'image' ? (
                      <div style={{ padding: 12, color: 'var(--ink-muted)', fontSize: 12.5 }}>
                        {cb.src || 'Image'}
                      </div>
                    ) : (
                      <div dangerouslySetInnerHTML={{ __html: runsToHtml(cb.runs) }} />
                    )}
                  </div>
                ))}
              </div>
            ))}
          </div>
        )}

        {b.kind === 'board' && b.boardSvg && (
          <div
            className="block-code-card"
            style={{ padding: 12, background: 'var(--bg-surface)', textAlign: 'center' }}
            dangerouslySetInnerHTML={{ __html: sanitizeSvg(b.boardSvg) }}
          />
        )}

        {b.kind === 'countdown' && (
          <div className="block-callout" style={{ background: 'var(--callout-light-orange)', borderColor: 'var(--border-orange)' }}>
            <span style={{ fontSize: 20 }}>⏳</span>
            <div>
              <strong>{b.countdownDate || 'Countdown'}</strong>
            </div>
          </div>
        )}

        {b.kind === 'file' && (
          <div className="block-callout" style={{ background: 'var(--callout-light-gray)', borderColor: 'var(--border-gray)' }}>
            <span style={{ fontSize: 19 }}>📎</span>
            <div>
              <strong>{b.fileName || b.src || 'Attachment'}</strong>
            </div>
          </div>
        )}

        {b.kind === 'dataTable' && (
          <div className="block-callout" style={{ background: 'var(--callout-light-purple)', borderColor: 'var(--border-purple)' }}>
            <span style={{ fontSize: 19 }}>🗂️</span>
            <div>
              <strong>{b.src || 'Embedded Database'}</strong>
            </div>
          </div>
        )}
      </div>
    );
  };

  return (
    <>
      <div className="workspace-scroll" ref={scrollRef} onScroll={handleWorkspaceScroll}>
        {showFindBar && (
          <div
            style={{
              maxWidth: 'var(--doc-max-width)',
              margin: '0 auto 12px',
              display: 'flex',
              alignItems: 'center',
              gap: 8,
              padding: '8px 12px',
              borderRadius: 14,
              background: 'var(--bg-sheet)',
              border: '1px solid var(--line-strong)',
              boxShadow: 'var(--shadow-card)',
            }}
          >
            <IconSearch size={16} />
            <input
              className="field-input"
              style={{ border: 'none', padding: '4px 6px', boxShadow: 'none' }}
              value={findQuery}
              onChange={(e) => setFindQuery(e.target.value)}
              placeholder={dict.findPlaceholder}
              autoFocus
            />
            <span style={{ fontSize: 12, color: 'var(--ink-muted)', whiteSpace: 'nowrap' }}>
              {findMatches.size} {dict.matchesCount}
            </span>
            <button
              type="button"
              className="icon-btn"
              style={{ width: 30, height: 30 }}
              aria-label="Close find"
              onClick={() => {
                setShowFindBar(false);
                setFindQuery('');
              }}
            >
              <IconClose size={15} />
            </button>
          </div>
        )}

        <article className="doc-paper">
          {coverUrl && (remoteImages || !isRemoteHttpUrl(coverUrl)) && (
            <div
              className={`doc-cover-wrap ${coverMenuOpen || repositioningCover ? 'controls-open' : ''}`}
              onClick={() => !doc.readOnly && setCoverMenuOpen((v) => !v)}
            >
              <img
                src={coverUrl}
                alt="Document cover"
                className="doc-cover-img"
                style={{ objectPosition: `50% ${coverPosY}%` }}
              />
              <div className="doc-cover-scrim" />
              {!doc.readOnly && (
                <>
                  <button
                    type="button"
                    className="doc-cover-trigger"
                    aria-label={dict.changeCover}
                    aria-expanded={coverMenuOpen}
                    onClick={(e) => {
                      e.stopPropagation();
                      setCoverMenuOpen((v) => !v);
                    }}
                  >
                    <IconImage size={14} />
                  </button>
                  <div className="doc-cover-actions" onClick={(e) => e.stopPropagation()}>
                    <button
                      type="button"
                      className="doc-cover-pill"
                      onClick={() => {
                        setCoverMenuOpen(false);
                        setShowCoverPicker(true);
                      }}
                    >
                      {dict.changeCover}
                    </button>
                    <span className="doc-cover-sep" aria-hidden="true" />
                    <button
                      type="button"
                      className="doc-cover-pill"
                      onClick={() => setRepositioningCover((v) => !v)}
                    >
                      {dict.repositionCover}
                    </button>
                    <span className="doc-cover-sep" aria-hidden="true" />
                    <button
                      type="button"
                      className="doc-cover-pill doc-cover-pill-icon"
                      aria-label={dict.removeCover}
                      title={dict.removeCover}
                      onClick={async () => {
                        const targetId = doc.id;
                        setCover(null);
                        setCoverMenuOpen(false);
                        setRepositioningCover(false);
                        try {
                          const saved = await api.updateDocumentMeta({ id: targetId, clearCover: true });
                          if (mountedRef.current && latestRef.current.id === targetId) {
                            onDocUpdated(saved);
                          }
                        } catch {
                          if (mountedRef.current && latestRef.current.id === targetId) {
                            scheduleSave();
                          }
                        }
                      }}
                    >
                      <IconClose size={13} />
                    </button>
                  </div>
                </>
              )}
              {repositioningCover && cover && (
                <div
                  style={{
                    position: 'absolute',
                    left: 16,
                    right: 16,
                    bottom: 12,
                    display: 'flex',
                    alignItems: 'center',
                    gap: 10,
                    padding: '6px 12px',
                    borderRadius: 99,
                    background: 'rgba(18,20,22,0.7)',
                    color: '#fff',
                  }}
                >
                  <span style={{ fontSize: 12 }}>Y</span>
                  <input
                    type="range"
                    min={-0.5}
                    max={0.5}
                    step={0.02}
                    value={cover.y}
                    style={{ flex: 1 }}
                    onChange={(e) => {
                      const nextY = parseFloat(e.target.value);
                      setCover({ ...cover, y: nextY });
                      scheduleSave();
                    }}
                  />
                  <button
                    type="button"
                    className="doc-cover-pill"
                    onClick={() => {
                      setRepositioningCover(false);
                      void flushSave();
                    }}
                  >
                    {dict.done}
                  </button>
                </div>
              )}
            </div>
          )}

          <div className="doc-inner">
            {(icon || (!doc.readOnly && (!icon || !coverUrl))) && (
              <div className="doc-header-controls">
                {icon && (
                  <button
                    type="button"
                    className={`doc-icon-badge ${coverUrl ? '' : 'no-cover'}`}
                    onClick={() => !doc.readOnly && setShowIconPicker(true)}
                    aria-label="Document icon"
                  >
                    {icon}
                  </button>
                )}
                {!doc.readOnly && (!icon || !coverUrl) && (
                  <div className="doc-meta-triggers">
                    {!icon && (
                      <button type="button" className="doc-meta-trigger" onClick={() => setShowIconPicker(true)}>
                        <IconSparkle size={14} /> {dict.addIcon}
                      </button>
                    )}
                    {!coverUrl && (
                      <button type="button" className="doc-meta-trigger" onClick={() => setShowCoverPicker(true)}>
                        <IconImage size={14} /> {dict.addCover}
                      </button>
                    )}
                  </div>
                )}
              </div>
            )}

            <textarea
              ref={titleRef}
              className="doc-title-input"
              value={title}
              readOnly={doc.readOnly}
              rows={1}
              placeholder={dict.untitled}
              onChange={(e) => {
                setTitle(e.target.value);
                scheduleSave();
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  const first = blocks[0];
                  if (first) editableRefs.current.get(first.id)?.focus();
                }
              }}
            />

            <div className="doc-meta-line">
              <span>{doc.markdown ? dict.mdDocKind : dict.richDocKind}</span>
              <span aria-hidden="true">·</span>
              <span>
                {doc.wordCount} {dict.wordsUnit}
              </span>
              {doc.tags.map((tag) => (
                <span key={tag} className="doc-tag">
                  #{tag}
                </span>
              ))}
            </div>

            {sourceMode ? (
              <textarea
                className="md-source-editor"
                value={sourceText}
                readOnly={!doc.markdown || doc.readOnly}
                onChange={(e) => {
                  setSourceText(e.target.value);
                  scheduleSave();
                }}
                spellCheck={false}
              />
            ) : (
              <div
                className="blocks-canvas"
                onClick={(e) => {
                  const sel = window.getSelection();
                  if (sel && !sel.isCollapsed) return;
                  const target = e.target as HTMLElement | null;
                  if (!target) return;
                  const inlineEl = target.closest('[data-inline]') as HTMLElement | null;
                  if (inlineEl) {
                    const raw = inlineEl.getAttribute('data-inline');
                    if (raw) {
                      try {
                        const parsed = JSON.parse(raw) as { kind?: string; targetId?: string; href?: string };
                        if (parsed.kind === 'docLink' && parsed.targetId && onOpenDoc) {
                          e.preventDefault();
                          e.stopPropagation();
                          onOpenDoc(parsed.targetId);
                          return;
                        }
                        if (parsed.href) {
                          const safe = sanitizeLinkHref(parsed.href);
                          if (safe && /^(https?:|mailto:)/i.test(safe)) {
                            e.preventDefault();
                            e.stopPropagation();
                            void api.openExternalUrl(safe).catch(() => {});
                            return;
                          }
                        }
                      } catch {
                        // ignore invalid inline payload
                      }
                    }
                  }
                  const linkEl = target.closest('a[data-href], a[href]') as HTMLAnchorElement | null;
                  if (linkEl) {
                    e.preventDefault();
                    const rawHref = linkEl.getAttribute('data-href') || linkEl.getAttribute('href');
                    const safe = sanitizeLinkHref(rawHref);
                    if (safe && /^(https?:|mailto:)/i.test(safe)) {
                      void api.openExternalUrl(safe).catch((err) => {
                        onToast(err instanceof Error ? err.message : String(err));
                      });
                    } else if (safe && safe.startsWith('#') && safe.length > 1) {
                      const anchor = document.getElementById(safe.slice(1));
                      anchor?.scrollIntoView({ behavior: 'smooth', block: 'center' });
                    }
                  }
                }}
              >
                {blocks.map((b, i) => renderBlock(b, i))}
                {!doc.readOnly && (
                  <button
                    type="button"
                    onClick={() => insertBlockAfter(blocks[blocks.length - 1]?.id ?? null, 'text')}
                    style={{
                      marginTop: 12,
                      padding: '10px 4px',
                      textAlign: 'left',
                      color: 'var(--ink-muted)',
                      fontSize: 13.5,
                      opacity: 0.72,
                    }}
                  >
                    + {dict.addBlock}…
                  </button>
                )}
              </div>
            )}
          </div>
        </article>
      </div>

      {!doc.readOnly && (
        <div
          className={`format-dock ${railCollapsed ? 'rail-collapsed' : ''} ${inspectorOpen ? 'inspector-open' : ''}`}
          role="toolbar"
          aria-label="Formatting toolbar"
        >
          {!sourceMode && (
            <div className="dock-pin-start">
              <button
                type="button"
                className="dock-btn dock-btn-insert"
                onClick={() => {
                  slashTriggerBlockIdRef.current = null;
                  setShowInsertSheet(true);
                }}
                aria-label={dict.addBlock}
              >
                <IconPlus size={17} />
              </button>
              <span className="dock-sep" />
            </div>
          )}

          <div className="dock-scroll-track">
            {!sourceMode && (
              <>
                <button
                  type="button"
                  className="dock-btn"
                  onClick={() => setShowTurnInto(true)}
                  style={{ fontSize: 12.5 }}
                  aria-label={dict.turnInto}
                >
                  Aa
                </button>
                <span className="dock-sep" />
                <button type="button" className="dock-btn" onMouseDown={(e) => e.preventDefault()} onClick={() => applyInlineCommand('bold')} aria-label="Bold">
                  <strong>B</strong>
                </button>
                <button type="button" className="dock-btn" onMouseDown={(e) => e.preventDefault()} onClick={() => applyInlineCommand('italic')} aria-label="Italic">
                  <em>I</em>
                </button>
                <button type="button" className="dock-btn" onMouseDown={(e) => e.preventDefault()} onClick={() => applyInlineCommand('underline')} aria-label="Underline">
                  <u>U</u>
                </button>
                <button type="button" className="dock-btn" onMouseDown={(e) => e.preventDefault()} onClick={() => applyInlineCommand('strikeThrough')} aria-label="Strikethrough">
                  <s>S</s>
                </button>
                <button type="button" className="dock-btn" onMouseDown={(e) => e.preventDefault()} onClick={() => applyInlineCommand('code')} aria-label="Inline code">
                  <IconCode size={16} />
                </button>
                <button type="button" className="dock-btn" onMouseDown={(e) => e.preventDefault()} onClick={() => setShowColorSheet(true)} aria-label="Text color">
                  <IconPalette size={16} />
                </button>
                <button type="button" className="dock-btn" onMouseDown={(e) => e.preventDefault()} onClick={() => applyInlineCommand('link')} aria-label="Insert link">
                  <IconLink size={16} />
                </button>
                <span className="dock-sep" />
                <button type="button" className="dock-btn" onClick={() => moveFocusedBlock(-1)} aria-label="Move up">
                  <IconArrowUp size={15} />
                </button>
                <button type="button" className="dock-btn" onClick={() => moveFocusedBlock(1)} aria-label="Move down">
                  <IconArrowDown size={15} />
                </button>
                {focusedBlockId && (
                  <button type="button" className="dock-btn" onClick={() => removeBlock(focusedBlockId)} aria-label={dict.delete}>
                    <IconTrash size={15} />
                  </button>
                )}
                <span className="dock-sep" />
                <button
                  type="button"
                  className="dock-btn"
                  disabled={undoStack.length === 0}
                  onClick={handleUndo}
                  aria-label="Undo"
                >
                  <IconUndo size={16} />
                </button>
                <button
                  type="button"
                  className="dock-btn"
                  disabled={redoStack.length === 0}
                  onClick={handleRedo}
                  aria-label="Redo"
                >
                  <IconRedo size={16} />
                </button>
                <span className="dock-sep" />
              </>
            )}
            <button
              type="button"
              className={`dock-btn ${sourceMode ? 'active' : ''}`}
              style={{ fontSize: 12 }}
              onClick={() => void toggleSourceMode()}
            >
              {sourceMode ? dict.richMode : dict.sourceMode}
            </button>
          </div>

          <div className="dock-pin-end">
            <span className="dock-sep" />
            <button
              type="button"
              className="dock-btn"
              onClick={() => {
                (document.activeElement as HTMLElement | null)?.blur?.();
                void flushSave();
              }}
              aria-label="Hide keyboard"
            >
              <IconKeyboardHide size={17} />
            </button>
          </div>
        </div>
      )}

      {/* PORTALED OVERLAYS (COVER, ICON, INSERT, TURN INTO, COLOR, LIGHTBOX) */}
      {showCoverPicker && (
        <ModalShell
          portal
          wide
          title={dict.coverPickerTitle}
          onClose={() => setShowCoverPicker(false)}
          headerActions={
            <button type="button" className="pill-btn primary" onClick={() => void handlePickCoverPhoto()}>
              <IconImage size={15} /> {dict.uploadPhoto}
            </button>
          }
        >
          {COVER_SERIES.map((series) => (
            <div key={series.id}>
              <div style={{ fontSize: 12.5, fontWeight: 700, color: 'var(--ink-muted)', letterSpacing: '0.04em' }}>
                {dict[series.labelKey]}
              </div>
              <div className="cover-thumb-grid">
                {series.items.map((name) => (
                  <button
                    key={name}
                    type="button"
                    className={`cover-thumb-btn ${cover?.src?.includes(name) ? 'active' : ''}`}
                    onClick={() => void handleApplyPresetCover(name)}
                  >
                    <img
                      src={name.startsWith('studio-') ? `/canvases/${name}.webp` : `/covers/thumb/${name}.jpg`}
                      alt={name}
                      loading="lazy"
                    />
                  </button>
                ))}
              </div>
            </div>
          ))}
        </ModalShell>
      )}

      {showIconPicker && (
        <ModalShell
          variant="sheet"
          portal
          title={dict.addIcon}
          hideClose
          onClose={() => setShowIconPicker(false)}
          headerActions={
            icon ? (
              <button type="button" className="pill-btn danger" onClick={() => void handleSelectDocIcon(null)}>
                {dict.removeIcon}
              </button>
            ) : undefined
          }
        >
          <div className="emoji-grid">
            {DOC_ICONS.map((em) => (
              <button
                key={em}
                type="button"
                className="emoji-cell"
                onClick={() => void handleSelectDocIcon(em)}
              >
                {em}
              </button>
            ))}
          </div>
        </ModalShell>
      )}

      {showInsertSheet && (
        <ModalShell
          variant="sheet"
          portal
          title={dict.addBlock}
          onClose={() => {
            slashTriggerBlockIdRef.current = null;
            setShowInsertSheet(false);
          }}
        >
          <div className="tile-grid">
            {[
              { label: dict.blockParagraph, icon: <IconParagraph size={16} />, action: () => insertBlockAfter(focusedBlockId, 'text') },
              { label: dict.blockH1, icon: <IconHeading1 size={16} />, action: () => insertBlockAfter(focusedBlockId, 'heading', { level: 1 }) },
              { label: dict.blockH2, icon: <IconHeading2 size={16} />, action: () => insertBlockAfter(focusedBlockId, 'heading', { level: 2 }) },
              { label: dict.blockH3, icon: <IconHeading3 size={16} />, action: () => insertBlockAfter(focusedBlockId, 'heading', { level: 3 }) },
              { label: dict.blockTodo, icon: <IconTodo size={16} />, action: () => insertBlockAfter(focusedBlockId, 'todo', { done: false }) },
              { label: dict.blockBullet, icon: <IconList size={16} />, action: () => insertBlockAfter(focusedBlockId, 'bullet') },
              { label: dict.blockOrdered, icon: <IconOrderedList size={16} />, action: () => insertBlockAfter(focusedBlockId, 'ordered') },
              { label: dict.blockCallout, icon: <IconCallout size={16} />, action: () => insertBlockAfter(focusedBlockId, 'callout') },
              { label: dict.blockQuote, icon: <IconQuote size={16} />, action: () => insertBlockAfter(focusedBlockId, 'quote') },
              { label: dict.blockCode, icon: <IconCode size={16} />, action: () => insertBlockAfter(focusedBlockId, 'code', { lang: 'TypeScript' }) },
              {
                label: dict.blockMermaid,
                icon: <IconSparkle size={16} />,
                action: () =>
                  insertBlockAfter(focusedBlockId, 'code', {
                    lang: 'Mermaid',
                    runs: [{ text: 'flowchart LR\n  A[Idea] --> B[Draft]\n  B --> C[Ship]', marks: {} }],
                  }),
              },
              { label: dict.blockTable, icon: <IconTable size={16} />, action: () => insertBlockAfter(focusedBlockId, 'table') },
              { label: dict.blockImage, icon: <IconImage size={16} />, action: () => void handleInsertPhotoBlock() },
              { label: dict.blockDivider, icon: <IconDivider size={16} />, action: () => insertBlockAfter(focusedBlockId, 'divider') },
            ].map((tile) => (
              <button
                key={tile.label}
                type="button"
                className="tile-btn"
                onClick={() => {
                  const slashId = slashTriggerBlockIdRef.current;
                  slashTriggerBlockIdRef.current = null;
                  if (slashId) {
                    const slashBlock = latestRef.current.blocks.find((blk) => blk.id === slashId);
                    if (slashBlock && runsPlainText(slashBlock.runs) === '/') {
                      updateBlock(slashId, { runs: [] }, false);
                      setDomSyncVersion((v) => v + 1);
                    }
                  }
                  tile.action();
                  setShowInsertSheet(false);
                }}
              >
                <span className="tile-icon-well">{tile.icon}</span>
                <span>{tile.label}</span>
              </button>
            ))}
          </div>
        </ModalShell>
      )}

      {showTurnInto && (
        <ModalShell variant="sheet" portal title={dict.turnInto} onClose={() => setShowTurnInto(false)}>
          <div className="tile-grid">
            {(
              [
                ['text', <IconParagraph size={16} />, dict.blockParagraph],
                ['heading', <IconHeading1 size={16} />, dict.blockH1, 1],
                ['heading', <IconHeading2 size={16} />, dict.blockH2, 2],
                ['heading', <IconHeading3 size={16} />, dict.blockH3, 3],
                ['todo', <IconTodo size={16} />, dict.blockTodo],
                ['bullet', <IconList size={16} />, dict.blockBullet],
                ['ordered', <IconOrderedList size={16} />, dict.blockOrdered],
                ['quote', <IconQuote size={16} />, dict.blockQuote],
                ['callout', <IconCallout size={16} />, dict.blockCallout],
                ['code', <IconCode size={16} />, dict.blockCode],
              ] as [string, React.ReactNode, string, number?][]
            ).map(([kind, tileIcon, label, level]) => (
              <button
                key={label}
                type="button"
                className="tile-btn"
                onClick={() => turnFocusedBlockInto(kind, level)}
              >
                <span className="tile-icon-well">{tileIcon}</span>
                <span>{label}</span>
              </button>
            ))}
          </div>
        </ModalShell>
      )}

      {showColorSheet && (
        <ModalShell
          variant="sheet"
          portal
          title={`${dict.textColorLabel} & ${dict.highlightLabel}`}
          bodyStyle={{ display: 'flex', flexDirection: 'column', gap: 16 }}
          onClose={() => setShowColorSheet(false)}
        >
          <div>
            <div style={{ fontSize: 12.5, fontWeight: 600, color: 'var(--ink-muted)', marginBottom: 8 }}>
              {dict.textColorLabel}
            </div>
            <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap' }}>
              {INK_COLORS.map((c) => (
                <button
                  key={c.key || 'def'}
                  type="button"
                  className="pill-btn"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => applySpanColor('tc', c.key)}
                >
                  <span
                    style={{
                      width: 14,
                      height: 14,
                      borderRadius: '50%',
                      background: c.key ? `var(--c-${c.key})` : 'var(--ink-primary)',
                    }}
                  />
                  {c.label}
                </button>
              ))}
            </div>
          </div>
          <div>
            <div style={{ fontSize: 12.5, fontWeight: 600, color: 'var(--ink-muted)', marginBottom: 8 }}>
              {dict.highlightLabel}
            </div>
            <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap' }}>
              {HIGHLIGHT_COLORS.map((c) => (
                <button
                  key={c.key || 'none'}
                  type="button"
                  className="pill-btn"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => applySpanColor('bg', c.key)}
                >
                  <span
                    style={{
                      width: 14,
                      height: 14,
                      borderRadius: 4,
                      background: c.key ? `var(--hl-${c.key})` : 'transparent',
                      border: '1px solid var(--line-strong)',
                    }}
                  />
                  {c.label}
                </button>
              ))}
            </div>
          </div>
        </ModalShell>
      )}

      {lightboxUrl &&
        createPortal(
          <div className="lightbox-overlay" onClick={() => setLightboxUrl(null)}>
            <img src={lightboxUrl} alt="Full preview" onClick={(e) => e.stopPropagation()} />
            <button
              type="button"
              className="pill-btn"
              style={{ marginTop: 18, background: 'rgba(255,255,255,0.16)', color: '#fff', borderColor: 'rgba(255,255,255,0.28)' }}
              onClick={() => setLightboxUrl(null)}
            >
              <IconClose size={15} /> {dict.done}
            </button>
          </div>,
          document.body
        )}
    </>
  );
};
