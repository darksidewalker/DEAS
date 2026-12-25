import { useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { MediaItem } from '../../lib/media';
import type { MediaBulk, MediaDirector, MediaRole, MovieMedia as PoolItem } from '../../lib/movieManifest';
import { clipFrame, describePicture, openClip } from '../../lib/analysis';
import { prepare } from '../forge/ReferenceImages';
import { MediaPanel } from '../media/MediaPanel';
import type { MediaRoots, MediaSort, MediaType, MediaView } from '../media/MediaLibrary';
import { ReferencesOverlay } from '../studio/ReferencesOverlay';
import { ReferenceAssignmentBar } from '../studio/ReferenceAssignmentBar';
import { ReferenceThumbnail } from '../studio/ReferenceThumbnail';
import { ReferencePeople, pictureLabels, type VideoRef } from '../studio/ReferencesPanel';
import { labelCharacters } from '../../lib/forge';
import { MoviePlayer } from './MoviePlayer';
import { sceneCaps } from './SceneInputs';

const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const GLYPH: Record<string, string> = { image: '▣', video: '▶', audio: '♪' };

/**
 * The picture as a vision model takes it, scaled like Prompt Forge and Media Analysis send pictures, then described through the same
 * native describe command Media Analysis uses, in its short form: one or two sentences (at most ~40 words) the planner can read for
 * many pictures at once. Only the description text is kept.
 */
export async function describeMediaPicture(root: string, modelId: string, src: string, name: string): Promise<string> {
  const response = await fetch(src);
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const blob = await response.blob();
  const type = blob.type.startsWith('image/') ? blob.type : `image/${(name.split('.').pop() ?? 'png').toLowerCase().replace('jpg', 'jpeg')}`;
  const image = await prepare(new File([blob], name, { type }));
  const out = await describePicture(root, modelId, image, [], { temperature: 0.2, presencePenalty: 0 }, crypto.randomUUID(), () => undefined, true);
  return (out.description || out.text).trim();
}

/** A clip is described from its middle frame: the first is often black or a title, and one picture is what the describe command takes. */
export async function describeMediaClip(root: string, modelId: string, path: string, toSrc: (path: string) => string): Promise<string> {
  const { count } = await openClip(path);
  return describeMediaPicture(root, modelId, toSrc(await clipFrame(path, Math.floor(count / 2), count)), 'frame.png');
}

/** The roles a medium can take in a scene of the family (LTX: when the whole movie is LTX), from the family's declared capabilities (as Generate's role bar offers them). */
export function mediaRoles(media: PoolItem['media'], family = 'minimax-h3'): MediaRole[] {
  const caps = sceneCaps(family);
  const roles: MediaRole[] = [];
  // An LTX reference is a keyframe with a time of its own: set in the scene's Inputs, not here.
  if (family === 'minimax-h3' && caps?.referenceMedia.includes(media)) roles.push('reference');
  if (media === 'image') for (const r of ['first', 'last'] as const) if (caps?.roles.includes(r)) roles.push(r);
  if (media === 'video' && caps?.roles.includes('source')) roles.push('source');
  return roles;
}
/** Prompt Forge's own picture-label names (characters, left-to-right groups, place, style, frames, pose, custom). */
const labelName = (t: (k: string, v?: Record<string, string>) => string, l: string) => l.startsWith('group-') ? t('forge.role.group', { n: labelCharacters(l).join(' + ') }) : t(`forge.role.${l.replace(/-\d+$/, '')}`, { n: l.slice(10) });

/**
 * What a reference medium is set to, for its card: the label (or *automatic*), the characters it holds in order, and what to take from it
 * — a *Custom* label without that is flagged.
 */
export function labelChip(t: (k: string, v?: Record<string, string>) => string, x: PoolItem, role: MediaRole): { text: string; missing: boolean } | null {
  if (role !== 'reference') return null;
  const who = x.boxes?.length ? x.boxes.map(b => b.n) : x.who ?? labelCharacters(x.label).map(Number);
  const what = !x.label ? (x.media === 'image' ? t('wizards.movie.media.chipAuto') : '') : who.length > 1 ? t('wizards.movie.media.chipCharacters', { n: who.join(' + ') }) : who.length ? t('forge.role.character', { n: String(who[0]) }) : labelName(t, x.label);
  const take = x.instructions?.trim();
  if (x.label === 'custom' && !take) return { text: `${what} — ${t('wizards.movie.media.chipTakeMissing')}`, missing: true };
  const text = take ? `${what ? `${what}: ` : ''}${take}` : what;
  return text ? { text, missing: false } : null;
}

export interface PoolScene { id: string; name: string }
export interface MovieMediaProps {
  media: PoolItem[];
  scenes: PoolScene[];
  /** Scene ids each medium is used in and its role there (read from the scenes' inputs). */
  usedIn: (path: string) => string[];
  roleOf: (path: string) => MediaRole;
  /** Placed by the plan (not by the user): a new suggested plan may move it. */
  planPlaced?: (path: string) => boolean;
  roots?: MediaRoots;
  onAdd: (items: PoolItem[]) => void;
  onRemove: (path: string) => void;
  onOpen: (path: string) => void;
  /** A medium dropped onto a scene card: add that scene to where it is used. */
  onDropOnScene: (path: string, sceneId: string) => void;
  /** A medium dropped onto another medium (or moved with Alt+arrow keys): it takes that place in the order. */
  onMove: (path: string, to: number) => void;
  onDescribe: (() => Promise<void>) | null;
  describing: boolean;
  open?: string;
  toSrc: (path: string) => string;
  /** Multi-selection: the selected media (box on a card, Ctrl/⌘+click, Shift+click for a range) and one setting for all of them. */
  selected?: string[];
  onSelect?: (paths: string[]) => void;
  onBulk?: (action: MediaBulk) => void;
  /** What a setting for the selection could not do (media that cannot take it, scenes that refused it). */
  bulkNote?: string;
  /** The family every scene is made with; a movie of both offers H3's roles. */
  family?: string;
}

/** Step 1's media: thrown in from Generate's own media panel; each card shows the whole picture, its note and where it is used. */
export function MovieMediaPool({ media, scenes, usedIn, roleOf, planPlaced = () => false, roots, onAdd, onRemove, onOpen, onDropOnScene, onMove, onDescribe, describing, open, toSrc, selected = [], onSelect, onBulk, bulkNote = '', family }: MovieMediaProps) {
  const { t } = useI18n();
  const anchor = useRef<string | null>(null);
  const isSelected = (path: string) => selected.includes(path);
  // Ctrl/⌘ toggles one card, Shift selects the range from the last one picked.
  const select = (path: string, range = false) => {
    if (!onSelect) return;
    if (range && anchor.current && media.some(x => x.path === anchor.current)) {
      const a = media.findIndex(x => x.path === anchor.current), b = media.findIndex(x => x.path === path);
      onSelect([...new Set([...selected, ...media.slice(Math.min(a, b), Math.max(a, b) + 1).map(x => x.path)])]);
    } else onSelect(isSelected(path) ? selected.filter(p => p !== path) : [...selected, path]);
    anchor.current = path;
  };
  const [take, setTake] = useState('');
  const bulkRoles = [...new Set(media.filter(x => isSelected(x.path)).flatMap(x => mediaRoles(x.media, family)))];
  const [picking, setPicking] = useState(false);
  const [picked, setPicked] = useState<MediaItem | null>(null);
  const [query, setQuery] = useState(''), [sort, setSort] = useState<MediaSort>('date'), [view, setView] = useState<MediaView>('tiles'), [type, setType] = useState<MediaType>('all');
  const [ghost, setGhost] = useState<{ name: string; x: number; y: number } | null>(null);
  const [dropAt, setDropAt] = useState<string | null>(null);
  const dragged = useRef(false);
  const add = (items: MediaItem[]) => onAdd(items.filter(i => i.path).map(i => ({ path: i.path!, media: i.media })));
  const pictures = media.filter(x => x.media !== 'audio').length;
  const sceneName = (id: string) => scenes.find(s => s.id === id)?.name ?? id;
  // Drag a card onto a scene card on the timeline, or onto another medium to put it in that place (pointer events: WebView2 intercepts
  // HTML drag-and-drop). The added list inside the media overlay takes the same gesture.
  const startDrag = (x: PoolItem, e: ReactPointerEvent) => {
    if ((e.button ?? 0) > 0 || e.isPrimary === false) return;
    const start = { x: e.clientX, y: e.clientY };
    dragged.current = false;
    const over = (ev: PointerEvent) => document.elementFromPoint?.(ev.clientX, ev.clientY) ?? null;
    const move = (ev: PointerEvent) => {
      if (!dragged.current && Math.abs(ev.clientX - start.x) + Math.abs(ev.clientY - start.y) < 6) return;
      dragged.current = true; setGhost({ name: fileName(x.path), x: ev.clientX, y: ev.clientY });
      const target = over(ev)?.closest('[data-movie-media-slot]')?.getAttribute('data-movie-media-slot') ?? null;
      setDropAt(target && target !== x.path ? target : null);
    };
    const stop = (ev: PointerEvent) => {
      window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', stop);
      setGhost(null); setDropAt(null);
      if (!dragged.current) return;
      const el = over(ev);
      const slot = el?.closest('[data-movie-media-slot]')?.getAttribute('data-movie-media-slot');
      if (slot) { if (slot !== x.path) onMove(x.path, media.findIndex(y => y.path === slot)); return; }
      const id = el?.closest('[data-movie-scene-card]')?.getAttribute('data-movie-scene-card');
      if (id) onDropOnScene(x.path, id);
    };
    window.addEventListener('pointermove', move); window.addEventListener('pointerup', stop);
  };
  // Alt+←/→ (or ↑/↓) moves the focused medium one place.
  const moveKey = (x: PoolItem, e: ReactKeyboardEvent) => {
    if (!e.altKey) return;
    const step = e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : 0;
    if (!step) return;
    e.preventDefault();
    const at = media.findIndex(y => y.path === x.path);
    if (at + step >= 0 && at + step < media.length) onMove(x.path, at + step);
  };
  return <div className="movie-media" data-movie-media>
    <div className="movie-button-group" role="group">
      <button type="button" className="action-button" data-movie-media-add onClick={() => setPicking(true)}>{t('wizards.movie.media.add')}</button>
      {onDescribe && <button type="button" className="forge-ghost" data-movie-media-describe disabled={describing || !pictures} title={t(pictures ? 'wizards.movie.media.describeHint' : 'wizards.movie.media.noPictures')} onClick={() => void onDescribe()}>{t(describing ? 'wizards.movie.media.describing' : 'wizards.movie.media.describe', { count: String(pictures) })}</button>}
    </div>
    {!media.length && <p className="forge-note" data-movie-media-empty>{t('wizards.movie.media.empty')}</p>}
    {!!media.length && <p className="forge-note">{t('wizards.movie.media.dragHint')} {onSelect ? t('wizards.movie.media.selectHint') : ''}</p>}
    {onBulk && !!selected.length && <div className="movie-media-bulk" role="group" aria-label={t('wizards.movie.media.selected', { count: String(selected.length) })} data-movie-media-bulk>
      <strong className="movie-media-bulk-count">{t('wizards.movie.media.selected', { count: String(selected.length) })}</strong>
      <label className="forge-field"><span>{t('wizards.movie.media.useIn')}</span>
        <select data-movie-media-bulk-scene value="" onChange={e => { const v = e.target.value; if (v) onBulk(v === 'auto' ? { kind: 'auto' } : { kind: 'scene', scene: v }); }}>
          <option value="">{t('wizards.movie.media.bulkChoose')}</option>
          <option value="auto">{t('wizards.movie.media.autoLong')}</option>
          {scenes.map(sc => <option key={sc.id} value={sc.id}>{t('wizards.movie.media.bulkAdd', { scene: sc.name })}</option>)}
        </select></label>
      {bulkRoles.length > 1 && <label className="forge-field"><span>{t('wizards.movie.media.as')}</span>
        <select data-movie-media-bulk-role value="" onChange={e => { if (e.target.value) onBulk({ kind: 'role', role: e.target.value as MediaRole }); }}>
          <option value="">{t('wizards.movie.media.bulkChoose')}</option>
          {bulkRoles.map(r => <option key={r} value={r}>{t(`studio.run.video.roles.${r}`)}</option>)}
        </select></label>}
      <label className="forge-field"><span>{t('wizards.movie.media.label')}</span>
        <select data-movie-media-bulk-label value="" onChange={e => { const v = e.target.value; if (v) onBulk({ kind: 'label', ...(v === '-auto' ? {} : { label: v }) }); }}>
          <option value="">{t('wizards.movie.media.bulkChoose')}</option>
          <option value="-auto">{t('wizards.movie.media.labelAuto')}</option>
          {pictureLabels.map(l => <option key={l} value={l}>{labelName(t, l)}</option>)}
        </select></label>
      <div className="movie-media-bulk-take">
        <label className="forge-field"><span>{t('wizards.movie.media.take')}</span>
          <input type="text" data-movie-media-bulk-take maxLength={4000} value={take} onChange={e => setTake(e.target.value)}
            onKeyDown={e => { if (e.key === 'Enter') onBulk({ kind: 'instructions', text: take }); }}/></label>
        <button type="button" className="forge-ghost" data-movie-media-bulk-take-apply onClick={() => onBulk({ kind: 'instructions', text: take })}>{t('wizards.movie.media.bulkApply')}</button>
      </div>
      <div className="movie-button-group">
        <button type="button" className="forge-ghost" data-movie-media-bulk-everywhere="on" onClick={() => onBulk({ kind: 'everywhere', on: true })}>{t('wizards.movie.everywhere')}</button>
        <button type="button" className="forge-ghost" data-movie-media-bulk-everywhere="off" onClick={() => onBulk({ kind: 'everywhere', on: false })}>{t('wizards.movie.media.bulkNotEverywhere')}</button>
        <button type="button" className="forge-ghost danger" data-movie-media-bulk-remove onClick={() => onBulk({ kind: 'remove' })}>{t('wizards.movie.media.bulkRemove')}</button>
        <button type="button" className="forge-ghost" data-movie-media-bulk-clear onClick={() => onSelect?.([])}>{t('wizards.movie.media.bulkClear')}</button>
      </div>
      {bulkNote && <p className="forge-note movie-media-bulk-note" role="status" data-movie-media-bulk-note>{bulkNote}</p>}
    </div>}
    {!!media.length && <ul className="movie-media-grid">
      {media.map(x => { const used = usedIn(x.path), chip = labelChip(t, x, roleOf(x.path)); return <li key={x.path} className={`library-card movie-media-card${open === x.path ? ' is-selected' : ''}${isSelected(x.path) ? ' is-picked' : ''}${dropAt === x.path ? ' is-drop-target' : ''}`} data-movie-media-item={x.path} data-movie-media-slot={x.path}>
        <button type="button" className="movie-media-main" data-movie-media-open={x.path} aria-label={t('wizards.movie.media.openNamed', { name: fileName(x.path) })} title={t('wizards.movie.media.moveHint')}
          onPointerDown={e => startDrag(x, e)} onKeyDown={e => moveKey(x, e)} onClick={e => { if (!dragged.current) { if (onSelect && (e.ctrlKey || e.metaKey || e.shiftKey)) select(x.path, e.shiftKey); else onOpen(x.path); } dragged.current = false; }}>
          <span className="movie-media-art">
            <ReferenceThumbnail reference={{ item: { name: fileName(x.path), path: x.path, src: toSrc(x.path), media: x.media }, second: 0, strength: 1, mediaMode: 'video' }}/>
            <span className="library-family-badge" aria-hidden="true">{GLYPH[x.media]}</span>
          </span>
          <span className="movie-media-caption">
            <strong className="wizards-name" title={x.path}>{fileName(x.path)}</strong>
            <span className={`movie-media-note${x.note?.trim() ? '' : ' is-empty'}`} data-movie-media-note-preview>{x.note?.trim() || t(x.media === 'image' ? 'wizards.movie.media.noNotePicture' : 'wizards.movie.media.noNote')}</span>
            {chip && <span className={`movie-media-chip${chip.missing ? ' is-missing' : ''}`} data-movie-media-label-chip>{chip.text}</span>}
            <span className="movie-media-used" data-movie-media-used>{x.everywhere ? t('wizards.movie.everywhereChip') : used.length ? t(planPlaced(x.path) ? 'wizards.movie.media.usedInPlan' : 'wizards.movie.media.usedIn', { scenes: used.map(sceneName).join(', '), role: t(`studio.run.video.roles.${roleOf(x.path)}`) }) : t('wizards.movie.media.auto')}</span>
          </span>
        </button>
        {onSelect && <label className="movie-media-pick" title={t('wizards.movie.media.selectHint')}><input type="checkbox" data-movie-media-select={x.path} aria-label={t('wizards.movie.media.select', { name: fileName(x.path) })} checked={isSelected(x.path)}
          onChange={() => undefined} onClick={e => { e.stopPropagation(); select(x.path, e.shiftKey); }}/></label>}
        <button type="button" className="movie-x movie-media-remove" data-movie-media-remove aria-label={t('wizards.movie.media.remove', { name: fileName(x.path) })} title={t('wizards.movie.media.remove', { name: fileName(x.path) })} onClick={() => onRemove(x.path)}>✕</button>
      </li>; })}
    </ul>}
    {ghost && <span className="movie-drag-ghost" style={{ left: ghost.x + 12, top: ghost.y + 12 }} aria-hidden="true">{ghost.name}</span>}
    {picking && <ReferencesOverlay subtitle={t('wizards.movie.media.title')} pickerHint={t('studio.run.video.roles.pick')} onClose={() => setPicking(false)} onDropItems={add}
      picker={<MediaPanel selected={picked} onSelect={setPicked} roots={roots} controls={{ query, onQuery: setQuery, sort, onSort: setSort, view, onView: setView, type, onType: setType }}/>}>
      <ReferenceAssignmentBar selected={picked} actions={[{ id: 'movie', label: t('wizards.movie.media.addOne'), reason: !picked?.path ? t('studio.run.video.roles.pick') : media.some(x => x.path === picked.path) ? t('wizards.movie.media.already') : undefined, assign: () => { if (picked) add([picked]); } }]}/>
      {/* What is in the movie, right where it is dropped: shown at once, removable and in the order the planner reads it. */}
      <section className="movie-media-added" data-movie-media-added aria-label={t('wizards.movie.media.inMovie', { count: String(media.length) })}>
        <h5 className="movie-subtitle">{t('wizards.movie.media.inMovie', { count: String(media.length) })}</h5>
        {!media.length ? <p className="forge-note" data-movie-media-added-empty>{t('wizards.movie.media.dropHere')}</p> : <ol className="movie-media-added-list">
          {media.map((x, n) => <li key={x.path} className={`movie-media-added-item${dropAt === x.path ? ' is-drop-target' : ''}`} data-movie-media-added-item={x.path} data-movie-media-slot={x.path}>
            <button type="button" className="movie-media-added-main" aria-label={t('wizards.movie.media.moveNamed', { name: fileName(x.path), n: String(n + 1) })} title={t('wizards.movie.media.moveHint')}
              onPointerDown={e => startDrag(x, e)} onKeyDown={e => moveKey(x, e)} onClick={() => { dragged.current = false; }}>
              <span className="movie-media-added-n" aria-hidden="true">{n + 1}</span>
              <span className="movie-media-added-art"><ReferenceThumbnail reference={{ item: { name: fileName(x.path), path: x.path, src: toSrc(x.path), media: x.media }, second: 0, strength: 1, mediaMode: 'video' }}/></span>
              <span className="wizards-name" title={x.path}>{fileName(x.path)}</span>
            </button>
            <button type="button" className="movie-x movie-media-remove" data-movie-media-added-remove aria-label={t('wizards.movie.media.remove', { name: fileName(x.path) })} title={t('wizards.movie.media.remove', { name: fileName(x.path) })} onClick={() => onRemove(x.path)}>✕</button>
          </li>)}
        </ol>}
      </section>
    </ReferencesOverlay>}
  </div>;
}

/**
 * A medium's own settings: the whole medium in the preview player, the full note, and how it is used — in which scenes (several, or
 * none = Auto: the planner decides), as what (the roles the scene model can take) and, for a reference picture, its Director label.
 * What the user sets here is binding for the planner.
 */
export function MovieMediaSettings({ item, scenes, used, current, refused, onNote, onAssign, onEverywhere = null, onDescribe = null, describing = false, toSrc, endpoint = '', root, roots, family }: { item: PoolItem; scenes: PoolScene[]; used: string[]; current: MediaRole; refused: string[]; onNote: (note: string) => void; onAssign: (scenes: string[], role: MediaRole, label?: string, director?: Omit<MediaDirector, 'label'>) => void; onEverywhere?: ((on: boolean) => void) | null; onDescribe?: (() => void) | null; describing?: boolean; toSrc: (p: string) => string; /** Prompt Forge's people finder (backend and environment) and the folders it reads pictures from. */ endpoint?: string; root?: string; roots?: MediaRoots ; family?: string }) {
  const { t } = useI18n();
  const roles = mediaRoles(item.media, family);
  const role = roles.includes(current) ? current : roles[0] ?? 'reference';
  const label = role === 'reference' && item.media === 'image' ? item.label ?? '' : '';
  const name = (id: string) => scenes.find(s => s.id === id)?.name ?? id;
  // Prompt Forge's Director options for this reference: what to take from it (required for Custom) and, for a character label, which
  // characters and in which order. They ride into every scene reference of this medium.
  const director: Omit<MediaDirector, 'label'> = { instructions: item.instructions, who: item.who, whoAxis: item.whoAxis, boxes: item.boxes };
  const setDirector = (patch: Partial<VideoRef>) => {
    const next = { ...director, ...patch };
    onAssign(used, role, ('label' in patch ? patch.label : label) || undefined, { instructions: next.instructions, who: next.who, whoAxis: next.whoAxis, boxes: next.boxes });
  };
  const asRef: VideoRef = { item: { name: fileName(item.path), path: item.path, src: toSrc(item.path), media: item.media }, second: 0, strength: 1, mediaMode: 'video', ...(label ? { label } : {}), ...(item.who ? { who: item.who } : {}), ...(item.whoAxis ? { whoAxis: item.whoAxis } : {}), ...(item.boxes ? { boxes: item.boxes } : {}) };
  return <div className="wizards-step movie-media-settings" data-movie-media-settings={item.path}>
    <MoviePlayer path={item.path} media={item.media} toSrc={toSrc} data-movie-media-player/>
    {onEverywhere && <div className="movie-media-everywhere" data-movie-media-everywhere>
      <label className="movie-check"><input type="checkbox" data-movie-media-everywhere-check checked={!!item.everywhere} onChange={e => onEverywhere(e.target.checked)}/> <strong>{t('wizards.movie.everywhere')}</strong></label>
      <span className="forge-note">{t('wizards.movie.everywhereHint')}</span>
    </div>}
    <label className="forge-field"><span>{t('wizards.movie.media.noteLabel')}</span>
      <textarea rows={4} maxLength={2000} data-movie-media-note value={item.note ?? ''} placeholder={t(item.media === 'image' ? 'wizards.movie.media.notePicture' : 'wizards.movie.media.noteOther')} onChange={e => onNote(e.target.value)}/></label>
    {item.media !== 'audio' && onDescribe && <div className="wizards-row movie-button-group">
      <button type="button" className="forge-ghost" data-movie-media-describe-one disabled={describing} title={t(item.media === 'video' ? 'wizards.movie.media.describeClipHint' : 'wizards.movie.media.describeOneHint')} onClick={onDescribe}>{t(describing ? 'wizards.movie.media.describing' : item.note?.trim() ? 'wizards.movie.media.describeAgain' : item.media === 'video' ? 'wizards.movie.media.describeClip' : 'wizards.movie.media.describeOne')}</button>
    </div>}
    <fieldset className="movie-media-use" data-movie-media-use>
      <legend>{t('wizards.movie.media.useIn')}</legend>
      <label className="forge-note movie-check"><input type="checkbox" data-movie-media-auto checked={!used.length} onChange={e => { if (e.target.checked) onAssign([], role, label || undefined); }}/> {t('wizards.movie.media.autoLong')}</label>
      {!scenes.length && <p className="forge-note">{t('wizards.movie.media.noScenes')}</p>}
      {scenes.map(s => <label key={s.id} className="forge-note movie-check"><input type="checkbox" data-movie-media-scene={s.id} checked={used.includes(s.id)}
        onChange={e => onAssign(e.target.checked ? [...used, s.id] : used.filter(x => x !== s.id), role, label || undefined)}/> {s.name}</label>)}
    </fieldset>
    <div className="wizards-fields">
      <label className="forge-field"><span>{t('wizards.movie.media.as')}</span>
        <select data-movie-media-role value={role} disabled={roles.length < 2} onChange={e => onAssign(used, e.target.value as MediaRole, undefined)}>
          {roles.map(r => <option key={r} value={r}>{t(`studio.run.video.roles.${r}`)}</option>)}
        </select></label>
      {role === 'reference' && item.media === 'image' && <label className="forge-field"><span>{t('wizards.movie.media.label')}</span>
        <select data-movie-media-label value={label} onChange={e => onAssign(used, role, e.target.value || undefined, item.instructions ? { instructions: item.instructions } : {})}>
          <option value="">{t('wizards.movie.media.labelAuto')}</option>
          {pictureLabels.map(l => <option key={l} value={l}>{labelName(t, l)}</option>)}
        </select></label>}
    </div>
    {role === 'reference' && <div className="movie-media-director" data-movie-media-director>
      <label className="forge-field"><span>{t('wizards.movie.media.take')}</span>
        <input type="text" data-movie-media-instructions maxLength={4000} value={item.instructions ?? ''} aria-label={t('studio.run.video.instructionsOf', { name: fileName(item.path) })}
          placeholder={t(label === 'custom' ? 'studio.run.video.instructionsNeeded' : 'studio.run.video.instructions')} onChange={e => setDirector({ instructions: e.target.value || undefined })}/></label>
      {label === 'custom' && !item.instructions?.trim() && <p className="error-message" data-movie-media-custom-needed>{t('studio.run.video.instructionsNeeded')}</p>}
      {item.media === 'image' && labelCharacters(label).length > 0 && <ReferencePeople prominent r={asRef} label={label} title={fileName(item.path)} onChange={setDirector} endpoint={endpoint} root={root} inputRoot={roots?.input} outputRoot={roots?.output} allowEmpty={false}/>}
    </div>}
    {!!refused.length && <p className="error-message" role="alert" data-movie-media-refused>{t('wizards.movie.media.refused', { scenes: refused.map(name).join(', ') })}</p>}
  </div>;
}
