/**
 * Draws Ctrl+F matches. Page text uses the CSS Custom Highlight API; engines without it, and always the text inside
 * text fields (which no highlight can reach), get boxes in a fixed layer. Neither touches the searched nodes.
 */
import type { FieldMatch, FindMatch } from './findText';

const ALL = 'deas-find';
const CURRENT = 'deas-find-current';
const MAX_BOXES = 500;

interface Highlights { registry: Map<string, unknown>; Highlight: new (...ranges: Range[]) => { priority: number } }
function highlights(): Highlights | null {
  const registry = (globalThis.CSS as unknown as { highlights?: Highlights['registry'] } | undefined)?.highlights;
  const Highlight = (globalThis as unknown as { Highlight?: Highlights['Highlight'] }).Highlight;
  return registry && Highlight ? { registry, Highlight } : null;
}

const rectsOf = (range: Range): DOMRect[] => Array.from(range.getClientRects?.() ?? []);

type Box = { left: number; top: number; width: number; height: number };

/** Where characters of a field sit, measured on a hidden copy of its text; the field itself is only read. */
function measureField(field: FieldMatch['field'], layer: HTMLElement) {
  const style = getComputedStyle(field), area = field instanceof HTMLTextAreaElement;
  const twin = document.createElement('div');
  for (const key of ['font', 'letterSpacing', 'lineHeight', 'padding', 'borderWidth', 'textIndent', 'textTransform', 'wordSpacing', 'wordBreak', 'overflowWrap', 'tabSize', 'textAlign', 'direction'] as const) twin.style[key] = style[key];
  const borders = (parseFloat(style.borderLeftWidth) || 0) + (parseFloat(style.borderRightWidth) || 0);
  Object.assign(twin.style, { position: 'fixed', left: '0px', top: '0px', visibility: 'hidden', boxSizing: 'border-box', borderStyle: 'solid', whiteSpace: area ? style.whiteSpace || 'pre-wrap' : 'pre' });
  // A textarea's scrollbar takes width away from its text, so the copy gets the inner width.
  twin.style.width = `${area ? field.clientWidth + borders : field.offsetWidth}px`;
  const text = document.createTextNode(field.value);
  twin.append(text);
  layer.append(twin);
  const origin = twin.getBoundingClientRect();
  return {
    boxes(match: FieldMatch): Box[] {
      const range = document.createRange();
      range.setStart(text, Math.min(match.start, text.length));
      range.setEnd(text, Math.min(match.end, text.length));
      const box = field.getBoundingClientRect();
      return rectsOf(range).map(r => ({
        left: box.left + r.left - origin.left - field.scrollLeft,
        // An input centers its single line; a textarea starts at the top and scrolls.
        top: area ? box.top + r.top - origin.top - field.scrollTop : box.top + (box.height - r.height) / 2,
        width: r.width, height: r.height,
      }));
    },
    remove: () => twin.remove(),
  };
}

/** The part of the window where this element's content can be seen (scrolled-away text gets no box). */
function visibleArea(element: Element) {
  const area = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
  for (let el: Element | null = element; el && el !== document.body; el = el.parentElement) {
    const style = getComputedStyle(el);
    if ((!style.overflowX || style.overflowX === 'visible') && (!style.overflowY || style.overflowY === 'visible')) continue;
    const r = el.getBoundingClientRect();
    if (!r.width && !r.height) continue;
    area.left = Math.max(area.left, r.left); area.top = Math.max(area.top, r.top);
    area.right = Math.min(area.right, r.right); area.bottom = Math.min(area.bottom, r.bottom);
  }
  return area;
}

const anchorOf = (match: FindMatch): Element | null => 'field' in match ? match.field : match.range.startContainer.parentElement;

export function paintMatches(matches: readonly FindMatch[], current: number, layer: HTMLElement) {
  const api = highlights();
  if (api) {
    const ranges = matches.flatMap(m => 'range' in m ? [m.range] : []);
    api.registry.set(ALL, new api.Highlight(...ranges));
    const active = matches[current];
    const top = new api.Highlight(...(active && 'range' in active ? [active.range] : []));
    top.priority = 1;
    api.registry.set(CURRENT, top);
  }
  layer.replaceChildren();
  // Fixed children inside a transformed dialog are placed relative to it, not to the window.
  const origin = layer.getBoundingClientRect();
  const fields = new Map<FieldMatch['field'], ReturnType<typeof measureField>>();
  const boxes: HTMLElement[] = [];
  for (let i = 0; i < matches.length && boxes.length < MAX_BOXES; i++) {
    const match = matches[i];
    if (!('field' in match) && api) continue;
    const anchor = anchorOf(match);
    if (!anchor?.isConnected) continue;
    let measured: Box[];
    if ('field' in match) {
      let twin = fields.get(match.field);
      if (!twin) fields.set(match.field, twin = measureField(match.field, layer));
      measured = twin.boxes(match);
    } else measured = rectsOf(match.range);
    if (!measured.length) continue;
    const area = visibleArea(anchor);
    for (const r of measured) {
      const left = Math.max(r.left, area.left), top = Math.max(r.top, area.top);
      const width = Math.min(r.left + r.width, area.right) - left, height = Math.min(r.top + r.height, area.bottom) - top;
      if (width <= 0 || height <= 0) continue;
      // A panel floating over the match hides it; its box must not be painted on top of that panel.
      const hit = document.elementFromPoint?.(left + width / 2, top + height / 2);
      if (hit && !hit.closest('[data-find-skip]') && !anchor.contains(hit) && !hit.contains(anchor)) continue;
      const box = document.createElement('div');
      box.className = i === current ? 'find-box is-current' : 'find-box';
      box.dataset.findMatch = String(i);
      Object.assign(box.style, { left: `${left - origin.left}px`, top: `${top - origin.top}px`, width: `${width}px`, height: `${height}px` });
      boxes.push(box);
    }
  }
  fields.forEach(twin => twin.remove());
  layer.append(...boxes);
}

export function clearMatches(layer: HTMLElement | null) {
  const api = highlights();
  api?.registry.delete(ALL);
  api?.registry.delete(CURRENT);
  layer?.replaceChildren();
}

/** Scrolls the scrollable panes (and a field's own text) until the match is in sight; nothing else moves. */
export function revealMatch(match: FindMatch, layer: HTMLElement) {
  const anchor = anchorOf(match);
  if (!anchor?.isConnected) return;
  let rect = (): Box | undefined => 'range' in match ? rectsOf(match.range)[0] : undefined;
  if ('field' in match) {
    const field = match.field;
    rect = () => { const twin = measureField(field, layer); const first = twin.boxes(match)[0]; twin.remove(); return first; };
    const first = rect(), box = field.getBoundingClientRect();
    if (first && (first.top < box.top || first.top + first.height > box.bottom)) field.scrollTop += first.top - box.top - field.clientHeight / 2;
    if (first && (first.left < box.left || first.left + first.width > box.right)) field.scrollLeft += first.left - box.left - field.clientWidth / 2;
  }
  let moving = rect();
  const first: Element | null = 'field' in match ? anchor.parentElement : anchor;
  for (let el = first; el && el !== document.body && moving; el = el.parentElement) {
    const style = getComputedStyle(el);
    const y = el.scrollHeight > el.clientHeight && /auto|scroll/.test(style.overflowY);
    const x = el.scrollWidth > el.clientWidth && /auto|scroll/.test(style.overflowX);
    if (!x && !y) continue;
    const view = el.getBoundingClientRect();
    if (y && (moving.top < view.top || moving.top + moving.height > view.bottom)) el.scrollTop += moving.top - view.top - (view.height - moving.height) / 2;
    if (x && (moving.left < view.left || moving.left + moving.width > view.right)) el.scrollLeft += moving.left - view.left - (view.width - moving.width) / 2;
    moving = rect();
  }
}
