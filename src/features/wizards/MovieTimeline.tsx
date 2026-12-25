import { Fragment, useId, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { transitionOf, type MovieItem, type SceneTransition } from '../../lib/movieManifest';
import { ReferenceThumbnail } from '../studio/ReferenceThumbnail';
import { SceneInputMarks } from './SceneInputs';

export type MoviePanelTarget = { kind: 'scene'; id: string } | { kind: 'music' } | { kind: 'film' } | { kind: 'media'; path: string } | null;
const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
/** The state a scene card shows: making now, marked to be made again (*Remake*), or its own state. */
export const sceneState = (g: MovieItem, isRunning: boolean): string => isRunning ? 'running' : g.state === 'done' && g.remake ? 'remake' : g.state;
/** Width of a scene card on the scenes lane: proportional to its length, so the lanes read as a composition. */
const sceneWidth = (seconds: number) => Math.max(132, Math.round(seconds * 26));

export interface MovieTimelineProps {
  scenes: MovieItem[];
  music?: MovieItem;
  film?: MovieItem;
  /** Which card's settings are open in the panel. */
  open: MoviePanelTarget;
  onOpen: (target: MoviePanelTarget) => void;
  onAdd: () => void;
  /** Removes that scene (its × on the card). */
  onRemove: (id: string) => void;
  onRename: (id: string, title: string) => void;
  /** How the film goes into a scene: seamless (H3 continues the take), cut, or a blend of `seconds`. */
  onTransition: (id: string, kind: SceneTransition, seconds?: number) => void;
  /** Running job per scene id (the card shows *making …*). */
  running: (id: string) => boolean;
  /** Moves a scene (with its seamless chain) before or after another scene: dragged onto that card, or Alt+←/→. */
  onMove?: (id: string, targetId: string, side: 'before' | 'after') => void;
  /** Why scenes cannot be moved right now ('' = they can). */
  moveBlocked?: string;
  /** Why scenes cannot be added or removed right now ('' = they can). */
  structureBlocked?: string;
  /** The *Keep / Remake* switch under a made scene's card (Remake: *Make the movie* makes it again). */
  onRemake?: (id: string, on: boolean) => void;
  /** Why every transition stays a hard cut (a music video), or ''. */
  cutsOnly?: string;
  /** Scenes made with an LTX model cannot be joined seamlessly. */
  isLtx?: (scene: MovieItem) => boolean;
  toSrc: (path: string) => string;
}

/** A made scene shows a frame of its own clip; otherwise its first input (frames first, then references), like a Library card cover. */
function SceneCover({ scene, toSrc }: { scene: MovieItem; toSrc: (p: string) => string }) {
  const made = scene.state === 'done' ? scene.revisions.find(r => r.n === scene.revision)?.result?.outputId : undefined;
  if (made && /\.(mp4|webm|mkv|mov)$/i.test(made)) return <ReferenceThumbnail reference={{ item: { name: fileName(made), path: made, src: toSrc(made), media: 'video' }, second: 0, strength: 1, mediaMode: 'video' }}/>;
  const v = scene.inputs, first = v?.first ?? v?.last ?? v?.source ?? v?.refs?.find(r => r.media !== 'audio') ?? v?.refs?.[0];
  if (!first) return <span className="library-placeholder movie-card-placeholder" aria-hidden="true">▤</span>;
  return <ReferenceThumbnail reference={{ item: { name: fileName(first.path), path: first.path, src: toSrc(first.path), media: first.media }, second: 0, strength: 1, mediaMode: 'video' }}/>;
}

/**
 * The composition view: a scenes lane (one card per scene, width by length), a music lane and the film lane. + sits on the left; each
 * scene card has its own × to remove it; a card opens its settings in the non-blocking panel; a scene is renamed on its card with a short field.
 */
const BLENDS = [0.5, 1, 2];
const GLYPH: Record<SceneTransition, string> = { seamless: '⟿', cut: '│', blend: '⧖' };
export function MovieTimeline({ scenes, music, film, open, onOpen, onAdd, onRemove, onRename, onTransition, running, onMove, moveBlocked = '', structureBlocked = '', onRemake, cutsOnly = '', isLtx = g => !!g.family, toSrc }: MovieTimelineProps) {
  const { t } = useI18n();
  const blockedId = useId();
  const [renaming, setRenaming] = useState<{ id: string; title: string } | null>(null);
  const [ghost, setGhost] = useState<{ name: string; x: number; y: number } | null>(null);
  const [drop, setDrop] = useState<{ id: string; side: 'before' | 'after' } | null>(null);
  const dragged = useRef(false);
  const canMove = !!onMove && !moveBlocked;
  // Where a pointer over a scene card would put the dragged scene: the card's left half = before it, the right half = after it.
  const dropAt = (x: number, y: number, self: string) => {
    const card = document.elementFromPoint?.(x, y)?.closest('[data-movie-scene-card]');
    const id = card?.getAttribute('data-movie-scene-card');
    if (!card || !id || id === self) return null;
    const r = card.getBoundingClientRect();
    return { id, side: x < r.left + r.width / 2 ? 'before' as const : 'after' as const };
  };
  // Pointer events, not HTML drag-and-drop (WebView2 intercepts it), like the media cards.
  const startDrag = (g: MovieItem, label: string, e: ReactPointerEvent) => {
    dragged.current = false;
    if (!canMove || (e.button ?? 0) > 0 || e.isPrimary === false) return;
    const start = { x: e.clientX, y: e.clientY };
    const move = (ev: PointerEvent) => {
      if (!dragged.current && Math.abs(ev.clientX - start.x) + Math.abs(ev.clientY - start.y) < 6) return;
      dragged.current = true; setGhost({ name: label, x: ev.clientX, y: ev.clientY }); setDrop(dropAt(ev.clientX, ev.clientY, g.id));
    };
    const stop = (ev: PointerEvent) => {
      window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', stop);
      setGhost(null); setDrop(null);
      if (!dragged.current) return;
      const at = dropAt(ev.clientX, ev.clientY, g.id);
      if (at) onMove!(g.id, at.id, at.side);
    };
    window.addEventListener('pointermove', move); window.addEventListener('pointerup', stop);
  };
  const moveKey = (g: MovieItem, n: number, e: ReactKeyboardEvent) => {
    if (!e.altKey || !canMove || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
    e.preventDefault();
    // One place along the lane, skipping over a whole seamless chain (the moved scene's own chain moves with it).
    let start = n; while (start > 0 && scenes[start].continuous) start--;
    let end = n; while (end + 1 < scenes.length && scenes[end + 1].continuous) end++;
    if (e.key === 'ArrowLeft' && start > 0) onMove!(g.id, scenes[start - 1].id, 'before');
    if (e.key === 'ArrowRight' && end + 1 < scenes.length) onMove!(g.id, scenes[end + 1].id, 'after');
  };
  const name = (g: MovieItem, n: number) => g.title.trim() || t('wizards.movie.scene.untitled', { n: String(n + 1) });
  const state = (g: MovieItem) => t(`wizards.movie.shot.state.${sceneState(g, running(g.id))}`);
  const commit = () => { if (renaming) onRename(renaming.id, renaming.title.trim()); setRenaming(null); };
  return <>{structureBlocked && <p className="forge-note" id={blockedId} data-movie-scene-blocked>{structureBlocked}</p>}
  <div className="movie-timeline-wrap" data-movie-timeline-wrap>
    <div className="movie-timeline-tools" role="group" aria-label={t('wizards.movie.scenes')}>
      <button type="button" className="forge-ghost movie-icon-button" data-movie-scene-add aria-label={t('wizards.movie.scene.add')} title={structureBlocked || t('wizards.movie.scene.add')} disabled={!!structureBlocked} aria-describedby={structureBlocked ? blockedId : undefined} onClick={onAdd}>+</button>
    </div>
    <div className="movie-lanes">
      <div className="movie-lane is-video" data-movie-lane="scenes">
        <span className="movie-lane-label">{t('wizards.movie.lane.scenes')}</span>
        {!scenes.length && <p className="forge-note movie-lane-empty" data-movie-scenes-empty>{t('wizards.movie.scenesEmpty')}</p>}
        {!!scenes.length && <ol className="movie-timeline" data-movie-timeline>
          {scenes.map((g, n) => {
            const selected = open?.kind === 'scene' && open.id === g.id;
            const kind = transitionOf(g), value = kind === 'blend' ? `blend:${g.blend}` : kind;
            const blends = kind === 'blend' && !BLENDS.includes(g.blend!) ? [...BLENDS, g.blend!].sort((a, b) => a - b) : BLENDS;
            const foreign = isLtx(g) || (n > 0 && isLtx(scenes[n - 1]));
            return <Fragment key={g.id}>
            {n > 0 && <li className={`movie-boundary is-${kind}`} data-movie-boundary={g.id}>
              <span className="movie-boundary-glyph" aria-hidden="true">{GLYPH[kind]}</span>
              <select data-movie-transition={g.id} aria-label={t('wizards.movie.transition.label', { a: name(scenes[n - 1], n - 1), b: name(g, n) })} title={cutsOnly || t(`wizards.movie.transition.${kind}Hint`)} disabled={!!cutsOnly && kind === 'cut'} value={value}
                onChange={e => { const [k, sec] = e.target.value.split(':'); onTransition(g.id, k as SceneTransition, sec ? Number(sec) : undefined); }}>
                <option value="seamless" disabled={foreign || !!cutsOnly} title={foreign ? t('wizards.movie.shot.ltxSeamless') : undefined}>{t('wizards.movie.transition.seamless')}</option>
                <option value="cut">{t('wizards.movie.transition.cut')}</option>
                {blends.map(b => <option key={b} value={`blend:${b}`} disabled={!!cutsOnly}>{t('wizards.movie.transition.blend', { seconds: String(b) })}</option>)}
              </select>
            </li>}
            <li style={{ flexBasis: sceneWidth(g.seconds ?? 5) }}>
              <article className={`library-card movie-card${selected ? ' is-selected' : ''} is-${sceneState(g, running(g.id))}${drop?.id === g.id ? ` is-drop-${drop.side}` : ''}`}>
                <button type="button" className="library-card-main movie-card-main" aria-pressed={selected} data-movie-scene-card={g.id} title={moveBlocked || (onMove ? t('wizards.movie.scene.moveHint') : undefined)}
                  onPointerDown={e => startDrag(g, name(g, n), e)} onKeyDown={e => moveKey(g, n, e)}
                  onClick={() => { if (!dragged.current) onOpen({ kind: 'scene', id: g.id }); dragged.current = false; }}>
                  <span className="library-card-art movie-card-art">
                    <SceneCover scene={g} toSrc={toSrc}/>
                    <span className="library-family-badge" data-movie-scene-state>{state(g)}</span>
                    <span className="movie-card-flags">
                      {!!g.loras?.length && <span className="movie-flag" data-movie-flag="loras" title={t('wizards.movie.shot.settings', { count: String(g.loras.length) })}>{`◆${g.loras.length}`}</span>}
                    </span>
                  </span>
                  <span className="library-card-caption">
                    <strong data-movie-scene-name>{name(g, n)}</strong>
                    <span className="library-card-bottom"><span>{t('wizards.movie.scene.seconds', { seconds: String(g.seconds ?? 0) })}</span><SceneInputMarks inputs={g.inputs} toSrc={toSrc}/></span>
                  </span>
                </button>
                <button type="button" className="movie-x movie-card-remove" data-movie-scene-remove={g.id} disabled={!!g.locked || running(g.id) || !!structureBlocked} aria-label={t('wizards.movie.scene.removeNamed', { name: name(g, n) })} title={structureBlocked || t('wizards.movie.scene.remove')} aria-describedby={structureBlocked ? blockedId : undefined} onClick={() => onRemove(g.id)}>✕</button>
                {renaming?.id === g.id
                  ? <input className="movie-card-rename" data-movie-scene-rename-field aria-label={t('wizards.movie.scene.rename')} value={renaming.title} maxLength={40} size={14} autoFocus
                    onChange={e => setRenaming({ id: g.id, title: e.target.value })} onBlur={commit} onKeyDown={e => { if (e.key === 'Enter') commit(); if (e.key === 'Escape') setRenaming(null); }}/>
                  : <button type="button" className="library-text-button movie-card-rename-button" data-movie-scene-rename={g.id} disabled={!!g.locked} aria-label={t('wizards.movie.scene.renameNamed', { name: name(g, n) })} title={t('wizards.movie.scene.rename')} onClick={() => setRenaming({ id: g.id, title: g.title })}>✎</button>}
              </article>
              {onRemake && g.state === 'done' && <button type="button" role="switch" aria-checked={!!g.remake} className={`movie-remake-switch${g.remake ? ' is-remake' : ''}`} data-movie-scene-remake={g.id}
                disabled={!!g.locked || running(g.id)} aria-label={t('wizards.movie.scene.remakeNamed', { name: name(g, n) })} title={t('wizards.movie.scene.remakeHint')} onClick={() => onRemake(g.id, !g.remake)}>
                <span className="movie-remake-option is-keep">{t('wizards.movie.scene.keep')}</span><span className="movie-remake-option is-remake">{t('wizards.movie.scene.remake')}</span>
              </button>}
            </li>
            </Fragment>;
          })}
        </ol>}
      </div>
      {ghost && <span className="movie-drag-ghost" style={{ left: ghost.x + 12, top: ghost.y + 12 }} aria-hidden="true">{ghost.name}</span>}
      <div className="movie-lane is-music" data-movie-lane="music">
        <span className="movie-lane-label">{t('wizards.movie.lane.music')}</span>
        <button type="button" className={`library-card movie-card movie-wide-card is-music${open?.kind === 'music' ? ' is-selected' : ''}`} aria-pressed={open?.kind === 'music'} data-movie-music-card disabled={!scenes.length} onClick={() => onOpen({ kind: 'music' })}>
          <span className="movie-wide-glyph" aria-hidden="true">♪</span>
          <strong>{music?.file ? fileName(music.file) : t('wizards.movie.lane.musicEmpty')}</strong>
          <span className="forge-note">{music ? t(`wizards.movie.shot.state.${music.state}`) : t('wizards.movie.lane.optional')}</span>
        </button>
      </div>
      <div className="movie-lane is-film" data-movie-lane="film">
        <span className="movie-lane-label">{t('wizards.movie.lane.film')}</span>
        <button type="button" className={`library-card movie-card movie-wide-card is-film${open?.kind === 'film' ? ' is-selected' : ''}`} aria-pressed={open?.kind === 'film'} data-movie-film-card disabled={!film} onClick={() => onOpen({ kind: 'film' })}>
          <span className="movie-wide-glyph" aria-hidden="true">▶</span>
          <strong>{t('wizards.movie.film.title')}</strong>
          <span className="forge-note">{film ? t(`wizards.movie.shot.state.${film.state}`) : '—'}</span>
        </button>
      </div>
    </div>
  </div></>;
}
