/**
 * Ctrl+F: the text of the view on screen. Reading only - nothing in the page is wrapped, rewritten or re-rendered,
 * so React keeps its nodes and fields keep their value and selection.
 */
export interface TextMatch { range: Range }
export interface FieldMatch { field: HTMLTextAreaElement | HTMLInputElement; start: number; end: number }
export type FindMatch = TextMatch | FieldMatch;
export interface FindResult { matches: FindMatch[]; truncated: boolean; /** An embedded page (Comfy, theme editor) is on screen: its text is out of reach. */ frames: boolean }

export const MAX_MATCHES = 1000;
const MODAL = 'dialog[open], [aria-modal="true"]';
/** The find bar itself, the tab band and version hint (not the view), mirrors and screen-reader-only text. */
const SKIP = '[data-find-skip], [hidden], .aio-topbar > .aio-tabs, .footer, .prompt-mirror, .sr-only, .neural-sr-only';
const SKIP_TAGS = new Set(['script', 'style', 'noscript', 'template', 'select', 'option', 'canvas', 'video', 'audio', 'title', 'desc']);
const FIELD_TYPES = new Set(['text', 'search', 'url', 'email', 'tel', 'number']);

function shown(el: Element) {
  for (let e: Element | null = el; e; e = e.parentElement) if (e.hasAttribute('hidden') || getComputedStyle(e).display === 'none') return false;
  return getComputedStyle(el).visibility !== 'hidden';
}

/** An open modal covers the rest, so it is the view; otherwise the whole page. */
export function findScope(): HTMLElement {
  const modals = Array.from(document.querySelectorAll<HTMLElement>(MODAL)).filter(shown);
  const focused = document.activeElement?.closest<HTMLElement>(MODAL);
  return (focused && modals.includes(focused) ? focused : modals[modals.length - 1]) ?? document.body;
}

export function collectMatches(root: HTMLElement, query: string): FindResult {
  const result: FindResult = { matches: [], truncated: false, frames: false };
  // A case-insensitive pattern keeps the offsets of the original text, which lower-casing does not (Turkish İ).
  const pattern = query ? new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'giu') : null;
  const add = (match: FindMatch) => { if (result.matches.length < MAX_MATCHES) result.matches.push(match); else result.truncated = true; };
  // One run is the text a reader sees as one line of words: adjacent text nodes and inline elements.
  let run: Text[] = [];
  const flush = () => {
    if (!run.length || !pattern) { run = []; return; }
    const text = run.map(node => node.data).join('');
    let node = 0, before = 0;
    const at = (offset: number, end: boolean): [Text, number] => {
      while (node < run.length - 1 && (end ? offset > before + run[node].length : offset >= before + run[node].length)) before += run[node++].length;
      return [run[node], offset - before];
    };
    for (const hit of text.matchAll(pattern)) {
      const range = document.createRange();
      range.setStart(...at(hit.index, false));
      range.setEnd(...at(hit.index + hit[0].length, true));
      add({ range });
    }
    run = [];
  };
  const walk = (el: Element) => {
    if (result.truncated || SKIP_TAGS.has(el.localName) || el.matches(SKIP)) return;
    const style = getComputedStyle(el);
    if (style.display === 'none' || (style as CSSStyleDeclaration & { contentVisibility?: string }).contentVisibility === 'hidden') return;
    const visible = style.visibility !== 'hidden' && style.visibility !== 'collapse';
    const block = style.display !== 'inline' && style.display !== 'contents' && style.display !== '';
    if (block || el.localName === 'br') flush();
    if (el.localName === 'iframe') { if (visible) result.frames = true; return; }
    if (el instanceof HTMLTextAreaElement || el instanceof HTMLInputElement) {
      flush();
      if (pattern && visible && (el instanceof HTMLTextAreaElement || FIELD_TYPES.has(el.type))) {
        for (const hit of el.value.matchAll(pattern)) add({ field: el, start: hit.index, end: hit.index + hit[0].length });
      }
      return;
    }
    const closed = el.localName === 'details' && !(el as HTMLDetailsElement).open;
    for (let child = el.firstChild; child; child = child.nextSibling) {
      if (child.nodeType === Node.TEXT_NODE) { if (visible && !closed && (child as Text).length) run.push(child as Text); }
      else if (child.nodeType === Node.ELEMENT_NODE && (!closed || (child as Element).localName === 'summary')) walk(child as Element);
    }
    if (block) flush();
  };
  walk(root);
  flush();
  return result;
}

/** Whether two results mark the same place, so a refresh keeps the current one. */
export function sameMatch(a: FindMatch, b: FindMatch) {
  if ('field' in a) return 'field' in b && a.field === b.field && a.start === b.start;
  return 'range' in b && a.range.startContainer === b.range.startContainer && a.range.startOffset === b.range.startOffset;
}
