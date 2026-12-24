import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useI18n } from '../../i18n/I18nProvider';
import { collectMatches, findScope, sameMatch, MAX_MATCHES, type FindMatch } from '../../lib/findText';
import { clearMatches, paintMatches, revealMatch } from '../../lib/findPaint';
import './find.css';

/** Global search opens the bar with this event; Ctrl+F is the direct way. */
export const FIND_OPEN_EVENT = 'deas:find-open';
const REFRESH_MS = 150;
const none = { total: 0, current: 0, truncated: false, frames: false };

/** A native modal dialog makes everything outside it inert and paints over it, so the bar moves inside. */
const hostFor = (scope: HTMLElement) => scope instanceof HTMLDialogElement ? scope : document.body;

/** Ctrl+F: find in the view on screen. Stays mounted, so the query is kept for the session. */
export function FindBar() {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [result, setResult] = useState(none);
  const [host, setHost] = useState<HTMLElement | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const layer = useRef<HTMLDivElement>(null);
  const matches = useRef<FindMatch[]>([]);
  const current = useRef(0);
  const opener = useRef<HTMLElement | null>(null);

  const report = (truncated: boolean, frames: boolean) => {
    const next = { total: matches.current.length, current: current.current, truncated, frames };
    setResult(old => old.total === next.total && old.current === next.current && old.truncated === truncated && old.frames === frames ? old : next);
  };
  /** `jump` moves to the first match (a new query); a refresh keeps the current one and never scrolls. */
  const search = (jump: boolean, step = 0) => {
    const scope = findScope();
    setHost(hostFor(scope));
    const found = collectMatches(scope, query);
    const was = matches.current[current.current];
    let index = jump || !was ? 0 : found.matches.findIndex(match => sameMatch(match, was));
    if (index < 0) index = Math.min(current.current, found.matches.length - 1);
    if (step && found.matches.length) index = (index + step + found.matches.length) % found.matches.length;
    matches.current = found.matches;
    current.current = Math.max(0, index);
    if (layer.current) {
      const match = matches.current[current.current];
      if ((jump || step) && match) revealMatch(match, layer.current);
      paintMatches(matches.current, current.current, layer.current);
    }
    report(found.truncated, found.frames);
  };
  const latest = useRef(search);
  latest.current = search;

  const show = () => {
    const active = document.activeElement;
    if (!open && active instanceof HTMLElement) opener.current = active;
    setHost(hostFor(findScope()));
    setOpen(true);
    input.current?.focus();
    input.current?.select();
  };
  const close = () => {
    setOpen(false);
    const back = opener.current;
    if (back?.isConnected && !back.closest('[hidden]')) back.focus({ preventScroll: true });
    else input.current?.blur();
  };
  const actions = useRef({ show, open });
  actions.current = { show, open };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const command = (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey;
      // Non-Latin layouts type another letter on the F key; the physical key still counts there.
      const f = event.key.toLowerCase() === 'f' || (event.code === 'KeyF' && !/^[a-z]$/i.test(event.key));
      if (command && f) { event.preventDefault(); actions.current.show(); }
      // F3 would open WebView2's own find bar beside ours.
      else if (event.key === 'F3') { event.preventDefault(); if (actions.current.open) latest.current(false, event.shiftKey ? -1 : 1); else actions.current.show(); }
    };
    const onOpen = () => actions.current.show();
    window.addEventListener('keydown', onKey, true);
    window.addEventListener(FIND_OPEN_EVENT, onOpen);
    return () => { window.removeEventListener('keydown', onKey, true); window.removeEventListener(FIND_OPEN_EVENT, onOpen); };
  }, []);

  // Opening, or moving into a dialog, puts the caret in the query with the kept text selected.
  useLayoutEffect(() => { if (open) { input.current?.focus(); input.current?.select(); } }, [open, host]);

  useEffect(() => { if (open) latest.current(true); }, [open, query]);

  // The view changes under the bar (tab switch, log lines, typing, scrolling); follow it.
  useEffect(() => {
    if (!open) return;
    let refresh = 0, repaint = 0;
    const later = () => { if (!refresh) refresh = window.setTimeout(() => { refresh = 0; latest.current(false); }, REFRESH_MS); };
    const paint = () => { if (!repaint) repaint = window.setTimeout(() => { repaint = 0; if (layer.current) paintMatches(matches.current, current.current, layer.current); }, 16); };
    const ours = (node: Node) => node instanceof Element && node.closest('[data-find-skip]') !== null;
    const observer = new MutationObserver(list => {
      if (list.some(m => !ours(m.target) && !(m.type === 'childList' && [...m.addedNodes, ...m.removedNodes].every(ours)))) later();
    });
    observer.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['hidden', 'open', 'class', 'style', 'aria-modal', 'data-collapsed'] });
    document.addEventListener('input', later, true);
    document.addEventListener('scroll', paint, true);
    window.addEventListener('resize', paint);
    return () => {
      window.clearTimeout(refresh); window.clearTimeout(repaint);
      observer.disconnect();
      document.removeEventListener('input', later, true);
      document.removeEventListener('scroll', paint, true);
      window.removeEventListener('resize', paint);
      matches.current = []; current.current = 0;
      clearMatches(layer.current);
    };
  }, [open]);

  // Moving the bar into or out of a dialog remounts the layer; draw into the new one.
  useEffect(() => { if (open) latest.current(false); }, [host]);

  if (!open || !host) return null;
  const count = !query ? '' : !result.total ? t('find.none') : t('find.count', { current: String(result.current + 1), total: result.truncated ? `${MAX_MATCHES}+` : String(result.total) });
  return createPortal(
    <div className="find-root" data-find-skip="">
      <div ref={layer} className="find-layer" aria-hidden="true" />
      {/* A dialog role also makes a native video surface under the bar step aside instead of painting over it. */}
      <div className="find-bar" role="dialog" aria-label={t('find.title')} onKeyDown={event => {
        if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); close(); }
      }}>
        <input ref={input} type="text" data-find-input="" aria-label={t('find.query')} placeholder={t('find.placeholder')} value={query} maxLength={200} spellCheck={false}
          onChange={event => setQuery(event.target.value)}
          onKeyDown={event => {
            if (event.key !== 'Enter' || event.nativeEvent.isComposing) return;
            // Ctrl+Enter here must not reach Generate's Run shortcut.
            event.preventDefault(); event.stopPropagation();
            search(false, event.shiftKey ? -1 : 1);
          }} />
        <span className="find-count" role="status">{count}</span>
        <button type="button" className="action-button" aria-label={t('find.previous')} title={`${t('find.previous')} · Shift+Enter`} disabled={!result.total} onClick={() => search(false, -1)}>↑</button>
        <button type="button" className="action-button" aria-label={t('find.next')} title={`${t('find.next')} · Enter`} disabled={!result.total} onClick={() => search(false, 1)}>↓</button>
        <button type="button" className="action-button" aria-label={t('find.close')} title={`${t('find.close')} · Esc`} onClick={close}>×</button>
        {result.frames && <small className="find-note">{t('find.frames')}</small>}
      </div>
    </div>, host);
}
