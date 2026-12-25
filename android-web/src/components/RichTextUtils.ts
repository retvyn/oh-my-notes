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

function colorCssVar(name: string | null | undefined, prefix: 'c' | 'hl'): string | null {
  if (!name) return null;
  const clean = name.trim().toLowerCase();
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
      if (m.textColor) {
        styles.push(`color:${colorCssVar(m.textColor, 'c')}`);
        attrs.push(`data-tc="${escapeHtml(m.textColor)}"`);
      }
      if (m.bgColor) {
        styles.push(`background:${colorCssVar(m.bgColor, 'hl')};border-radius:4px;padding:0 2px`);
        attrs.push(`data-bg="${escapeHtml(m.bgColor)}"`);
      }
      if (styles.length > 0) {
        inner = `<span ${attrs.join(' ')} style="${styles.join(';')}">${inner}</span>`;
      }
      if (m.link) {
        inner = `<a href="${escapeHtml(m.link)}" data-href="${escapeHtml(m.link)}">${inner}</a>`;
      }
      return inner;
    })
    .join('');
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
      const href = el.getAttribute('data-href') || el.getAttribute('href');
      if (href) next.link = href;
    }
    const tc = el.getAttribute('data-tc');
    if (tc) next.textColor = tc;
    const bg = el.getAttribute('data-bg');
    if (bg) next.bgColor = bg;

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
