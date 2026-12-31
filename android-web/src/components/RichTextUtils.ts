import type { RichBlockDto, RichMarksDto, RichRunDto } from '../types';

let idCounter = 1;
export function nextBlockId(): string {
  return `blk-${Date.now().toString(36)}-${idCounter++}`;
}

function escapeHtml(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

const SAFE_TOKEN_RE = /^[a-z0-9-]+$/;

export function sanitizeColorToken(name: string | null | undefined): string | null {
  if (!name) return null;
  const clean = name.trim().toLowerCase();
  if (!clean || !SAFE_TOKEN_RE.test(clean)) return null;
  return clean;
}

export function sanitizeLinkHref(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) return null;
  if (trimmed.startsWith('//')) return null;
  if (trimmed.startsWith('#') || trimmed.startsWith('/') || trimmed.startsWith('./') || trimmed.startsWith('../')) {
    return trimmed;
  }
  const lower = trimmed.toLowerCase();
  if (lower.startsWith('https://') || lower.startsWith('http://') || lower.startsWith('mailto:')) {
    return trimmed;
  }
  if (/^[a-z][a-z0-9+.-]*:/i.test(trimmed)) {
    return null;
  }
  return trimmed;
}

const SVG_NS = 'http://www.w3.org/2000/svg';
const XLINK_NS = 'http://www.w3.org/1999/xlink';
const FRAGMENT_ID_RE = /^#[A-Za-z_][A-Za-z0-9_.:-]*$/;
const SAFE_DATA_IMAGE_RE = /^data:image\/(png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=\s]+$/i;
const UNSAFE_CSS_RE = /url\s*\(|expression\s*\(|@import|javascript:|vbscript:|behavior\s*:|-moz-binding|\\/i;

const ALLOWED_SVG_TAGS = new Set([
  'svg', 'g', 'defs', 'symbol', 'use', 'title', 'desc',
  'path', 'rect', 'circle', 'ellipse', 'line', 'polyline', 'polygon',
  'text', 'tspan', 'textpath', 'marker',
  'lineargradient', 'radialgradient', 'stop',
  'clippath', 'mask', 'pattern',
  'filter', 'fegaussianblur', 'feoffset', 'feblend', 'fecolormatrix',
  'fedropshadow', 'feflood', 'fecomposite', 'femerge', 'femergenode',
  'a', 'image',
]);

const ALLOWED_SVG_ATTRS = new Set([
  'id', 'class', 'role', 'tabindex',
  'viewbox', 'width', 'height', 'x', 'y', 'dx', 'dy',
  'rx', 'ry', 'cx', 'cy', 'r', 'x1', 'y1', 'x2', 'y2',
  'd', 'points', 'pathlength', 'preserveaspectratio',
  'fill', 'fill-opacity', 'fill-rule', 'color', 'opacity', 'visibility', 'display',
  'stroke', 'stroke-width', 'stroke-opacity', 'stroke-linecap', 'stroke-linejoin',
  'stroke-dasharray', 'stroke-dashoffset', 'stroke-miterlimit', 'vector-effect',
  'transform', 'transform-origin',
  'font-family', 'font-size', 'font-weight', 'font-style', 'font-variant',
  'text-anchor', 'text-decoration', 'dominant-baseline', 'alignment-baseline',
  'baseline-shift', 'letter-spacing', 'word-spacing', 'writing-mode', 'direction',
  'clip-path', 'clip-rule', 'mask', 'filter',
  'marker-start', 'marker-mid', 'marker-end', 'markerwidth', 'markerheight',
  'refx', 'refy', 'orient', 'markerunits',
  'offset', 'stop-color', 'stop-opacity', 'gradientunits', 'gradienttransform',
  'spreadmethod', 'fx', 'fy', 'fr',
  'patternunits', 'patterncontentunits', 'patterntransform',
  'clippathunits', 'maskunits', 'maskcontentunits', 'filterunits', 'primitiveunits',
  'stddeviation', 'flood-color', 'flood-opacity', 'in', 'in2', 'operator', 'result',
  'values', 'type', 'mode', 'k1', 'k2', 'k3', 'k4', 'edge-mode', 'edgemode',
  'startoffset', 'method', 'spacing', 'side', 'lengthadjust', 'textlength',
  'shape-rendering', 'text-rendering', 'image-rendering', 'paint-order',
  'style', 'href',
]);

function sanitizeSvgImageHref(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) return null;
  if (SAFE_DATA_IMAGE_RE.test(trimmed)) return trimmed;
  if (
    (trimmed.startsWith('/library/') || trimmed.startsWith('/covers/') || trimmed.startsWith('/canvases/')) &&
    !trimmed.includes('..')
  ) {
    return trimmed;
  }
  const lower = trimmed.toLowerCase();
  if (lower.startsWith('https://') || lower.startsWith('http://')) {
    return trimmed;
  }
  return null;
}

export function sanitizeSvg(rawSvg: string): string {
  if (!rawSvg || typeof DOMParser === 'undefined') return '';
  try {
    const doc = new DOMParser().parseFromString(rawSvg, 'image/svg+xml');
    if (doc.querySelector('parsererror')) return '';
    const srcRoot = doc.documentElement;
    if (!srcRoot || srcRoot.localName.toLowerCase() !== 'svg') return '';
    if (srcRoot.namespaceURI && srcRoot.namespaceURI !== SVG_NS) return '';

    const outDoc = document.implementation.createDocument(SVG_NS, 'svg', null);

    const copySafeAttrs = (src: Element, dst: Element, tagLower: string) => {
      for (const attr of Array.from(src.attributes)) {
        const local = attr.localName.toLowerCase();
        const full = attr.name.toLowerCase();
        const val = attr.value.trim();

        if (full === 'xmlns' || full.startsWith('xmlns:') || full.startsWith('xml:')) {
          continue;
        }
        if (local.startsWith('on') || full.startsWith('on')) {
          continue;
        }
        if (local === 'href') {
          let safeHref: string | null = null;
          if (tagLower === 'use') {
            safeHref = FRAGMENT_ID_RE.test(val) ? val : null;
          } else if (tagLower === 'image') {
            safeHref = sanitizeSvgImageHref(val);
          } else if (tagLower === 'a') {
            const candidate = sanitizeLinkHref(val);
            safeHref = candidate && !candidate.toLowerCase().startsWith('data:') ? candidate : null;
          }
          if (safeHref) {
            if (attr.namespaceURI === XLINK_NS) {
              dst.setAttributeNS(XLINK_NS, 'xlink:href', safeHref);
            } else {
              dst.setAttribute('href', safeHref);
            }
          }
          continue;
        }
        if (local === 'style') {
          if (val && !UNSAFE_CSS_RE.test(val)) {
            dst.setAttribute('style', val);
          }
          continue;
        }
        if (ALLOWED_SVG_ATTRS.has(local) || local.startsWith('aria-')) {
          if (
            (local === 'fill' || local === 'stroke' || local === 'clip-path' || local === 'mask' || local === 'filter' || local.startsWith('marker-')) &&
            /url\s*\(/i.test(val)
          ) {
            const m = val.match(/^url\(\s*['"]?(#[A-Za-z_][A-Za-z0-9_.:-]*)['"]?\s*\)$/);
            if (!m) continue;
            dst.setAttribute(attr.localName, `url(${m[1]})`);
            continue;
          }
          dst.setAttribute(attr.localName, attr.value);
        }
      }
    };

    const cloneClean = (src: Element, dst: Element) => {
      const tagLower = src.localName.toLowerCase();
      copySafeAttrs(src, dst, tagLower);
      for (const child of Array.from(src.childNodes)) {
        if (child.nodeType === Node.TEXT_NODE) {
          if (child.textContent) {
            dst.appendChild(outDoc.createTextNode(child.textContent));
          }
          continue;
        }
        if (child.nodeType !== Node.ELEMENT_NODE) continue;
        const el = child as Element;
        if (el.namespaceURI && el.namespaceURI !== SVG_NS) continue;
        const childLocal = el.localName;
        const childLower = childLocal.toLowerCase();
        if (!ALLOWED_SVG_TAGS.has(childLower)) continue;
        const nextEl = outDoc.createElementNS(SVG_NS, childLocal);
        cloneClean(el, nextEl);
        dst.appendChild(nextEl);
      }
    };

    cloneClean(srcRoot, outDoc.documentElement);
    return new XMLSerializer().serializeToString(outDoc.documentElement);
  } catch {
    return '';
  }
}

function colorCssVar(name: string | null | undefined, prefix: 'c' | 'hl'): string | null {
  const clean = sanitizeColorToken(name);
  if (!clean) return null;
  if (prefix === 'c') {
    return `var(--c-${clean}, inherit)`;
  }
  const hlKey = clean.startsWith('light-') ? clean : `light-${clean}`;
  return `var(--hl-${hlKey}, transparent)`;
}

export function runsToHtml(runs: RichRunDto[]): string {
  if (!runs || runs.length === 0) return '';
  return runs
    .map((run) => {
      const m = run.marks || {};
      if (m.inline) {
        const label =
          m.inline.kind === 'equation'
            ? m.inline.text || 'fx'
            : m.inline.kind === 'docLink'
            ? `@${m.inline.text || 'Note'}`
            : m.inline.text || m.inline.kind;
        const encoded = escapeHtml(JSON.stringify(m.inline));
        const chipBg = m.inline.kind === 'docLink' ? 'var(--accent-soft)' : 'var(--bg-surface-alt)';
        const chipFg = m.inline.kind === 'docLink' ? 'var(--accent)' : 'var(--ink-primary)';
        return `<span contenteditable="false" data-inline="${encoded}" style="display:inline-flex;align-items:center;padding:1px 7px;border-radius:6px;background:${chipBg};color:${chipFg};font-size:0.9em;font-weight:500;margin:0 2px;">${escapeHtml(
          label
        )}</span>`;
      }

      let inner = escapeHtml(run.text).replace(/\n/g, '<br/>');
      if (m.code) inner = `<code>${inner}</code>`;
      if (m.bold) inner = `<strong>${inner}</strong>`;
      if (m.italic) inner = `<em>${inner}</em>`;
      if (m.underline) inner = `<u>${inner}</u>`;
      if (m.strike) inner = `<s>${inner}</s>`;

      const styles: string[] = [];
      const attrs: string[] = [];
      const tcVar = colorCssVar(m.textColor, 'c');
      const tcTok = sanitizeColorToken(m.textColor);
      if (tcVar && tcTok) {
        styles.push(`color:${tcVar}`);
        attrs.push(`data-tc="${tcTok}"`);
      }
      const bgVar = colorCssVar(m.bgColor, 'hl');
      const bgTok = sanitizeColorToken(m.bgColor);
      if (bgVar && bgTok) {
        styles.push(`background:${bgVar};border-radius:4px;padding:0 2px`);
        attrs.push(`data-bg="${bgTok}"`);
      }
      const annKind = sanitizeColorToken(m.annotationKind);
      if (annKind) {
        attrs.push(`data-ann-kind="${annKind}"`);
        const annColor = sanitizeColorToken(m.annotationColor);
        if (annColor) {
          attrs.push(`data-ann-color="${annColor}"`);
        }
      }
      if (Array.isArray(m.comments) && m.comments.length > 0) {
        const cleanIds = m.comments.filter((c): c is string => typeof c === 'string' && c.length > 0);
        if (cleanIds.length > 0) {
          attrs.push(`data-comments="${escapeHtml(JSON.stringify(cleanIds))}"`);
        }
      }
      if (styles.length > 0 || attrs.length > 0) {
        const styleAttr = styles.length > 0 ? ` style="${styles.join(';')}"` : '';
        inner = `<span ${attrs.join(' ')}${styleAttr}>${inner}</span>`;
      }
      const safeHref = sanitizeLinkHref(m.link);
      if (safeHref) {
        inner = `<a href="${escapeHtml(safeHref)}" data-href="${escapeHtml(safeHref)}">${inner}</a>`;
      }
      return inner;
    })
    .join('');
}

function sameStringList(a?: string[], b?: string[]): boolean {
  const al = a?.length || 0;
  const bl = b?.length || 0;
  if (al !== bl) return false;
  for (let i = 0; i < al; i++) {
    if (a![i] !== b![i]) return false;
  }
  return true;
}

function sameMarks(a: RichMarksDto, b: RichMarksDto): boolean {
  return (
    !!a.bold === !!b.bold &&
    !!a.italic === !!b.italic &&
    !!a.underline === !!b.underline &&
    !!a.strike === !!b.strike &&
    !!a.code === !!b.code &&
    (a.link || '') === (b.link || '') &&
    (a.textColor || '') === (b.textColor || '') &&
    (a.bgColor || '') === (b.bgColor || '') &&
    (a.annotationKind || '') === (b.annotationKind || '') &&
    (a.annotationColor || '') === (b.annotationColor || '') &&
    sameStringList(a.comments, b.comments) &&
    !a.inline &&
    !b.inline
  );
}

export function domToRuns(root: HTMLElement): RichRunDto[] {
  const out: RichRunDto[] = [];

  function pushRun(text: string, marks: RichMarksDto) {
    if (!text && !marks.inline) return;
    const prev = out[out.length - 1];
    if (prev && sameMarks(prev.marks, marks)) {
      prev.text += text;
    } else {
      out.push({ text, marks: { ...marks } });
    }
  }

  function walk(node: Node, inherited: RichMarksDto) {
    if (node.nodeType === Node.TEXT_NODE) {
      const txt = node.textContent || '';
      if (txt) pushRun(txt, inherited);
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const el = node as HTMLElement;
    const tag = el.tagName.toLowerCase();

    if (tag === 'br') {
      pushRun('\n', inherited);
      return;
    }

    const inlineAttr = el.getAttribute('data-inline');
    if (inlineAttr) {
      try {
        const inline = JSON.parse(inlineAttr);
        pushRun('\uFFFC', { ...inherited, inline });
      } catch {
        pushRun(el.textContent || '', inherited);
      }
      return;
    }

    const next: RichMarksDto = { ...inherited };
    if (tag === 'strong' || tag === 'b') next.bold = true;
    if (tag === 'em' || tag === 'i') next.italic = true;
    if (tag === 'u') next.underline = true;
    if (tag === 's' || tag === 'strike' || tag === 'del') next.strike = true;
    if (tag === 'code') next.code = true;
    if (tag === 'a') {
      const href = sanitizeLinkHref(el.getAttribute('data-href') || el.getAttribute('href'));
      if (href) next.link = href;
    }
    const tc = sanitizeColorToken(el.getAttribute('data-tc'));
    if (tc) next.textColor = tc;
    const bg = sanitizeColorToken(el.getAttribute('data-bg'));
    if (bg) next.bgColor = bg;
    const annKind = sanitizeColorToken(el.getAttribute('data-ann-kind'));
    if (annKind) {
      next.annotationKind = annKind;
      const annColor = sanitizeColorToken(el.getAttribute('data-ann-color'));
      if (annColor) next.annotationColor = annColor;
    }
    const commentsAttr = el.getAttribute('data-comments');
    if (commentsAttr) {
      try {
        const parsed = JSON.parse(commentsAttr);
        if (Array.isArray(parsed)) {
          const clean = parsed.filter((c): c is string => typeof c === 'string' && c.length > 0);
          if (clean.length > 0) next.comments = clean;
        }
      } catch {
        // ignore malformed comment ids
      }
    }

    const isBlockTag =
      tag === 'div' ||
      tag === 'p' ||
      tag === 'li' ||
      tag === 'blockquote' ||
      tag === 'pre' ||
      /^h[1-6]$/.test(tag);
    if (isBlockTag && out.length > 0) {
      const prev = out[out.length - 1];
      if (prev && !prev.text.endsWith('\n')) {
        pushRun('\n', inherited);
      }
    }

    const childNodes = el.childNodes;
    for (let i = 0; i < childNodes.length; i++) {
      walk(childNodes[i], next);
    }
  }

  for (let i = 0; i < root.childNodes.length; i++) {
    walk(root.childNodes[i], {});
  }
  return out;
}

export function runsPlainText(runs: RichRunDto[]): string {
  return (runs || []).map((r) => r.text || '').join('');
}

export function createBlock(kind: string, extra: Partial<RichBlockDto> = {}): RichBlockDto {
  const base: RichBlockDto = {
    id: nextBlockId(),
    kind,
    runs: [],
    folded: false,
    children: [],
    ...extra,
  };

  if (kind === 'heading' && !base.level) base.level = 2;
  if (kind === 'todo' && base.done === undefined) base.done = false;
  if (kind === 'callout') {
    base.emoji = base.emoji || '💡';
    base.bg = base.bg || 'light-blue';
    base.border = base.border || 'blue';
    if (base.children.length === 0) {
      base.children = [createBlock('text')];
    }
  }
  if (kind === 'quote' && base.children.length === 0) {
    base.children = [createBlock('text')];
  }
  if (kind === 'code') {
    base.lang = base.lang || 'Plain Text';
    base.lines = true;
  }
  if (kind === 'table' && !base.table) {
    const mkCell = (txt: string) => ({
      blocks: [createBlock('text', { runs: txt ? [{ text: txt, marks: {} }] : [] })],
      colspan: 1,
      rowspan: 1,
      covered: false,
    });
    base.table = {
      colWidths: [160, 160, 160],
      headerRows: 1,
      headerCol: false,
      rows: [
        [mkCell('Column 1'), mkCell('Column 2'), mkCell('Column 3')],
        [mkCell(''), mkCell(''), mkCell('')],
      ],
    };
  }
  return base;
}

export function cloneBlocks(blocks: RichBlockDto[]): RichBlockDto[] {
  return JSON.parse(JSON.stringify(blocks)) as RichBlockDto[];
}
