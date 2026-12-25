import { useId, useLayoutEffect, useRef, useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { WANTED_LIMITS, type MovieManifest, type SegmentLimits } from '../../lib/movieManifest';
import { fileName, mediumAt, type PlanMode } from '../../lib/movieStory';
import { transitionOf, type Outline, type Transition } from '../../lib/moviePlanSteps';
import { OUTLINE_LIMITS, addOutlineScene, canBeSeamless, editOutlineCast, editOutlineScene, moveOutlineScene, outlineAddBlock, outlineChained, outlineFixed, outlineMoveBlock, outlineRemoveBlock, removeOutlineScene, sceneLosses, setOutlineTransition, snapSeconds, type OutlineBlock, type OutlineChange, type SceneLoss } from '../../lib/movieOutlineEdit';

/** What goes with a removed scene, as one phrase. */
export const lossText = (t: (key: string) => string, what: readonly SceneLoss[]) => what.map(x => t(`wizards.movie.plan.loss.${x}`)).join(', ');

/** A length field: what is typed stays until the field is left, and only a length on the model's grid is taken on the way. */
function Seconds({ value, limits, disabled, title, label, onChange }: { value: number; limits: SegmentLimits; disabled: boolean; title?: string; label: string; onChange: (v: number) => void }) {
  const [typed, setTyped] = useState<string | null>(null);
  return <input type="number" data-movie-outline-seconds aria-label={label} title={title} min={limits.min} max={limits.max} step={limits.step ?? 0.1} disabled={disabled} value={typed ?? value}
    onChange={e => { setTyped(e.target.value); const v = Number(e.target.value); if (e.target.value && snapSeconds(v, limits) === v) onChange(v); }}
    onBlur={() => { const v = Number(typed); if (typed && Number.isFinite(v)) onChange(snapSeconds(v, limits)); setTyped(null); }}/>;
}

/**
 * The outline as fields, shown whenever nothing is being written: story, style, cast, and each scene's title, length, transition and
 * beat. Scenes can also be added, removed and moved, before the first one is written and after *Stop* (`written`: each scene's state).
 * `movie` is the movie as the plan sees it, in the outline's order.
 */
export function MovieOutlineEditor({ outline, movie, mode, limits, written, failed = [], onChange }: { outline: Outline; movie: MovieManifest; mode: PlanMode; limits: SegmentLimits; written?: readonly ('written' | 'again' | undefined)[]; failed?: readonly { n: number; error: string }[]; onChange: (o: Outline, from?: OutlineChange['from']) => void }) {
  const { t } = useI18n();
  const list = outline.plan.segments;
  // A key per scene that moves with it, so a field keeps what is being typed and focus can follow the scene.
  const [keys, setKeys] = useState<number[]>(() => list.map((_, n) => n));
  const nextKey = useRef(list.length);
  const [notice, setNotice] = useState('');
  const root = useRef<HTMLDivElement>(null);
  const focus = useRef<{ scene: number; fields: string[] } | null>(null);
  const noteId = useId();
  useLayoutEffect(() => {
    const f = focus.current;
    if (!f) return;
    focus.current = null;
    const row = root.current?.querySelector(`[data-movie-outline-scene="${f.scene}"]`);
    for (const field of f.fields) { const el = row?.querySelector<HTMLInputElement>(`[data-movie-outline-${field}]`); if (el && !el.disabled) { el.focus(); return; } }
  }, [outline]);
  const edit = (o: Outline) => { setNotice(''); onChange(o); };
  /** Takes an added, removed or moved scene: keys follow, the change is announced with everything it had to adjust, focus follows. */
  const take = (change: OutlineChange | undefined, said: string, scene: number, fields: string[]) => {
    if (!change) return;
    setKeys(change.from.map(i => i === null ? nextKey.current++ : keys[i]));
    setNotice([said,
      change.opened ? t('wizards.movie.plan.outlineOpened') : '',
      change.cut.length ? t('wizards.movie.plan.outlineSeamCut', { scenes: change.cut.join(', ') }) : '',
      change.orphaned.length ? t('wizards.movie.plan.outlineOrphaned', { names: change.orphaned.map(fileName).join(', ') }) : '',
    ].filter(Boolean).join(' '));
    focus.current = { scene, fields };
    onChange(change.outline, change.from);
  };
  const reason = (b: OutlineBlock | undefined) => !b || b.why === 'edge' ? undefined
    : 'n' in b ? t(b.why === 'chain' ? 'wizards.movie.plan.outlineOrderChain' : 'wizards.movie.plan.outlineOrderLocked', { n: String(b.n) })
    : b.why === 'write' ? t('wizards.movie.plan.outlineOrderWrite')
    : b.why === 'only' ? t('wizards.movie.plan.outlineOrderOnly')
    : t('wizards.movie.plan.outlineOrderMax', { max: String(WANTED_LIMITS.scenes) });
  // What limits the order here, said once above the scenes (a disabled button cannot be reached by keyboard to read its title).
  const order = mode !== 'write';
  const limitsNote = !order ? [reason({ why: 'write' })!] : [
    list.some((_, n) => sceneLosses(movie, n).length) ? t('wizards.movie.plan.outlineOrderFollows') : '',
    ...Array.from({ length: list.length + 1 }, (_, n) => outlineChained(movie, n) ? reason({ why: 'chain', n: n + 1 })! : ''),
    ...list.map((_, n) => outlineRemoveBlock(outline, movie, mode, n)).map(b => b?.why === 'locked' ? reason(b)! : ''),
    list.length <= 1 ? reason({ why: 'only' })! : '',
    list.length >= WANTED_LIMITS.scenes ? reason({ why: 'max' })! : '',
  ].filter(Boolean);
  return <div ref={root} className="movie-outline-edit" role="group" aria-label={t('wizards.movie.plan.outlineEdit')} data-movie-outline-edit>
    <p className="forge-note">{t('wizards.movie.plan.outlineEditHint')}{written ? ` ${t('wizards.movie.plan.outlineEditWritten')}` : ''}</p>
    <label className="forge-field"><span>{t('wizards.movie.plan.lore')}</span>
      <textarea data-movie-outline-lore rows={5} maxLength={OUTLINE_LIMITS.lore} value={outline.plan.lore} onChange={e => edit({ ...outline, plan: { ...outline.plan, lore: e.target.value } })}/></label>
    <label className="forge-field"><span>{t('wizards.movie.plan.outlineStyle')}</span>
      <textarea data-movie-outline-style rows={2} maxLength={OUTLINE_LIMITS.style} value={outline.style ?? ''} onChange={e => edit({ ...outline, style: e.target.value })}/></label>
    {!!outline.cast.length && <ul className="movie-outline-cast is-edit" data-movie-outline-cast>{outline.cast.map((c, n) => <li key={n}>
      <input type="text" data-movie-outline-name aria-label={t('wizards.movie.plan.outlineName', { n: String(n + 1) })} maxLength={OUTLINE_LIMITS.name} value={c.name} onChange={e => edit(editOutlineCast(outline, n, { name: e.target.value }))}/>
      <textarea data-movie-outline-look aria-label={t('wizards.movie.plan.outlineLook', { name: c.name || String(n + 1) })} rows={2} maxLength={OUTLINE_LIMITS.look} value={c.look} onChange={e => edit(editOutlineCast(outline, n, { look: e.target.value }))}/>
    </li>)}</ul>}
    {!!limitsNote.length && <p className="forge-note" id={noteId} data-movie-outline-order-note>{limitsNote.join(' ')}</p>}
    <p className="forge-note movie-outline-notice" role="status" data-movie-outline-notice>{notice}</p>
    <ol className="movie-outline-scenes" data-movie-outline-scenes>{list.map((s, n) => {
      const fixed = outlineFixed(movie, mode, n), why = fixed ? t('wizards.movie.plan.outlineFixed') : undefined, seam = canBeSeamless(movie, n), num = String(n + 1);
      const button = (what: 'up' | 'down' | 'add' | 'remove', glyph: string, label: string, block: OutlineBlock | undefined, act: () => void) =>
        <button type="button" className="forge-ghost movie-icon-button" {...{ [`data-movie-outline-${what}`]: true }} aria-label={label} title={reason(block) ?? label} disabled={!!block}
          aria-describedby={block && block.why !== 'edge' && limitsNote.length ? noteId : undefined} onClick={act}>{glyph}</button>;
      const move = (to: number, fields: string[]) => () => {
        const change = moveOutlineScene(outline, movie, mode, n, to), now = change ? change.from.indexOf(n) + 1 : 0;
        take(change, t('wizards.movie.plan.outlineMoved', { n: String(now) }), now, fields);
      };
      const state = written?.[n], error = failed.find(f => f.n === n)?.error;
      return <li key={keys[n] ?? `at-${n}`} className={state === 'written' ? 'is-done' : error ? 'is-failed' : undefined} data-movie-outline-scene={n + 1}>
        <div className="wizards-row">
          <input type="text" data-movie-outline-title aria-label={t('wizards.movie.plan.segTitle')} maxLength={OUTLINE_LIMITS.title} value={s.title} onChange={e => edit(editOutlineScene(outline, n, { title: e.target.value }))}/>
          <Seconds value={s.seconds} limits={limits} disabled={fixed} title={why} label={t('wizards.movie.plan.segSeconds')} onChange={seconds => edit(editOutlineScene(outline, n, { seconds }))}/>
          {n > 0 && <select data-movie-outline-transition aria-label={t('wizards.movie.plan.outlineTransition')} title={why} disabled={fixed} value={transitionOf(s, n)} onChange={e => edit(setOutlineTransition(outline, n, e.target.value as Exclude<Transition, 'first'>))}>
            <option value="seamless" disabled={!seam} title={seam ? undefined : t('wizards.movie.shot.ltxSeamless')}>{t('wizards.movie.transition.seamless')}</option>
            <option value="cut">{t('wizards.movie.transition.cut')}</option>
            <option value="blend">{t('wizards.movie.transition.blend', { seconds: String(s.blend ?? 1) })}</option>
          </select>}
          {order && <span className="movie-outline-order" role="group" aria-label={t('wizards.movie.plan.outlineOrder', { n: num })}>
            {button('up', '↑', t('wizards.movie.plan.outlineUp', { n: num }), outlineMoveBlock(outline, movie, mode, n, n - 1), move(n - 1, ['up', 'down', 'title']))}
            {button('down', '↓', t('wizards.movie.plan.outlineDown', { n: num }), outlineMoveBlock(outline, movie, mode, n, n + 1), move(n + 1, ['down', 'up', 'title']))}
            {button('add', '+', t('wizards.movie.plan.outlineAdd', { n: num }), outlineAddBlock(outline, movie, mode, n + 1),
              () => take(addOutlineScene(outline, movie, mode, n + 1, snapSeconds(5, limits)), t('wizards.movie.plan.outlineAdded', { n: String(n + 2) }), n + 2, ['title']))}
            {button('remove', '✕', t('wizards.movie.plan.outlineRemove', { n: num }), outlineRemoveBlock(outline, movie, mode, n),
              () => {
                // Written text, a made clip or your own inputs would go with the scene: named before it goes.
                const lost = sceneLosses(movie, n, !!state);
                if (lost.length && !window.confirm(t('wizards.movie.plan.outlineRemoveConfirm', { n: num, title: s.title, what: lossText(t, lost) }))) return;
                take(removeOutlineScene(outline, movie, mode, n), t('wizards.movie.plan.outlineRemoved', { n: num }), Math.min(n + 1, list.length - 1), ['title']);
              })}
          </span>}
        </div>
        <textarea data-movie-outline-beat aria-label={t('wizards.movie.plan.segPrompt')} rows={2} maxLength={OUTLINE_LIMITS.beat} value={s.prompt} onChange={e => edit(editOutlineScene(outline, n, { prompt: e.target.value }))}/>
        {!!s.inputs?.length && <span className="forge-note" data-movie-outline-media>{t('wizards.movie.plan.rowMedia', { media: s.inputs.filter(i => mediumAt(movie, i.media)).map(i => `${fileName(i.media)} (${t(`studio.run.video.roles.${i.role}`)})`).join(', ') || t('wizards.movie.plan.placedNone') })}</span>}
        {state && <span className="forge-note movie-outline-mark" data-movie-outline-mark={state}>{state === 'written' ? '✓' : '↻'} {t(state === 'written' ? 'wizards.movie.plan.sceneWritten' : 'wizards.movie.plan.sceneAgain')}</span>}
        {error && <span className="error-message" data-movie-outline-failed>{error}</span>}
      </li>; })}</ol>
  </div>;
}
