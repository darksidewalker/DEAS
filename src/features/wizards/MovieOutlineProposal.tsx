import { useI18n } from '../../i18n/I18nProvider';
import type { MovieManifest } from '../../lib/movieManifest';
import { transitionOf, type Outline } from '../../lib/moviePlanSteps';
import { orderProblem, sceneLosses } from '../../lib/movieOutlineEdit';
import { outlineDiff, type OutlineRevision } from '../../lib/movieOutlineRevise';
import { mediumAt, type PlannedSegment } from '../../lib/movieStory';
import { lossText } from './MovieOutlineEditor';

/**
 * An outline changed by an instruction, before it is taken: what differs (story, style, cast, every scene with what it was), which scenes
 * would go with everything that goes with them, and which written scenes would be written again. `movie` is the movie as the plan sees it now.
 */
export function MovieOutlineProposal({ outline, movie, revision, instruction, written, again, musicAgain, onAccept, onReject }: {
  outline: Outline; movie: MovieManifest; revision: OutlineRevision; instruction: string;
  /** Which scenes of the present outline are written. */ written: readonly boolean[];
  /** Written scenes (1-based, in the proposed outline) that would be written again. */ again: readonly number[]; musicAgain: boolean;
  onAccept: () => void; onReject: () => void;
}) {
  const { t } = useI18n();
  const d = outlineDiff(outline, revision), list = revision.outline.plan.segments, old = outline.plan.segments;
  const seconds = Math.round(list.reduce((a, s) => a + s.seconds, 0) * 10) / 10;
  // The movie can have changed since the answer (a scene made or locked).
  const wrong = orderProblem(movie, old.length, revision.from);
  const blocked = wrong && 'n' in wrong ? t(wrong.why === 'chain' ? 'wizards.movie.plan.outlineOrderChain' : 'wizards.movie.plan.outlineOrderLocked', { n: String(wrong.n) }) : '';
  const badge = (state: 'new' | 'changed' | 'same') => <span className={`movie-plan-badge is-${state}`}>{t(`wizards.movie.plan.state.${state}`)}</span>;
  const line = (s: PlannedSegment, n: number) => {
    const kind = transitionOf(s, n);
    return [t('wizards.movie.scene.seconds', { seconds: String(s.seconds) }), ...(kind === 'first' ? [] : [t(`wizards.movie.transition.${kind}`, { seconds: String(s.blend ?? 1) })])].join(' · ');
  };
  const media = (s: PlannedSegment) => (s.inputs ?? []).filter(i => mediumAt(movie, i.media)).map(i => `${i.media.split(/[\\/]/).pop() ?? ''} (${t(`studio.run.video.roles.${i.role}`)})`).join(', ') || t('wizards.movie.plan.placedNone');
  const before = (text: string) => <details className="movie-plan-before"><summary className="forge-note">{t('wizards.movie.plan.before')}</summary><p className="movie-plan-text">{text || '—'}</p></details>;
  const placed = new Set(list.flatMap(s => s.inputs ?? []).map(i => i.media));
  const orphaned = [...new Set(d.removed.flatMap(n => old[n].inputs ?? []).map(i => i.media))].filter(k => { const x = mediumAt(movie, k); return !!x && !placed.has(k) && !x.everywhere; });
  return <div className="wizards-step" role="group" aria-label={t('wizards.movie.plan.revise.title')} data-movie-revision>
    <strong>{t('wizards.movie.plan.revise.proposal', { scenes: String(list.length), seconds: String(seconds) })}</strong>
    <p className="forge-note">{t('wizards.movie.plan.revise.asked', { text: instruction })}</p>
    <div className="movie-plan-preview">
    {d.lore && <div data-movie-revision-lore><p><strong>{t('wizards.movie.plan.lore')}</strong> {badge('changed')}</p><p className="movie-plan-text">{revision.outline.plan.lore}</p>{before(outline.plan.lore)}</div>}
    {d.style && <div data-movie-revision-style><p><strong>{t('wizards.movie.plan.outlineStyle')}</strong> {badge('changed')}</p><p className="movie-plan-text">{revision.outline.style}</p>{before(outline.style ?? '')}</div>}
    {(!!d.cast.length || !!d.castRemoved.length) && <ul className="movie-outline-cast" data-movie-revision-cast>
      {d.cast.map(c => <li key={c.entry.name}><strong>{c.entry.name}</strong> {badge(c.before ? 'changed' : 'new')} {c.entry.look}{c.before && before(c.before.look)}</li>)}
      {!!d.castRemoved.length && <li className="forge-note" data-movie-revision-cast-removed>{t('wizards.movie.plan.revise.castRemoved', { names: d.castRemoved.join(', ') })}</li>}
    </ul>}
    <ol className="movie-plan-scenes">{d.rows.map(r => <li key={r.n} className={`movie-plan-scene is-${r.status}`} data-movie-revision-scene={r.n} data-movie-revision-status={r.status}>
      <div className="movie-plan-scene-head">
        <span className="movie-step-n">{r.n}</span><strong>{r.scene.title}</strong>{badge(r.status)}
        <span className="forge-note">{line(r.scene, r.n - 1)}</span>
        {r.moved && <span className="forge-note" data-movie-revision-moved>{t('wizards.movie.plan.revise.moved', { n: String(r.from! + 1) })}</span>}
      </div>
      <p className="movie-plan-text">{r.scene.prompt}</p>
      {r.before && JSON.stringify(r.before.inputs ?? []) !== JSON.stringify(r.scene.inputs ?? []) && <p className="forge-note">{t('wizards.movie.plan.rowMedia', { media: media(r.scene) })}</p>}
      {r.before && <details className="movie-plan-before" data-movie-revision-before><summary className="forge-note">{t('wizards.movie.plan.before')}</summary>
        <p className="forge-note">{r.before.title} · {line(r.before, r.from!)}</p><p className="movie-plan-text">{r.before.prompt || '—'}</p>
        {JSON.stringify(r.before.inputs ?? []) !== JSON.stringify(r.scene.inputs ?? []) && <p className="forge-note">{t('wizards.movie.plan.rowMedia', { media: media(r.before) })}</p>}
      </details>}
    </li>)}</ol>
    </div>
    {d.removed.map(n => { const lost = sceneLosses(movie, n, written[n]), at = { n: String(n + 1), title: old[n].title };
      return <p key={n} className="forge-note" data-movie-revision-removed={n + 1}>{lost.length ? t('wizards.movie.plan.revise.removedLost', { ...at, what: lossText(t, lost) }) : t('wizards.movie.plan.revise.removed', at)}</p>; })}
    {!!orphaned.length && <p className="forge-note">{t('wizards.movie.plan.outlineOrphaned', { names: orphaned.map(k => k.split(/[\\/]/).pop() ?? '').join(', ') })}</p>}
    {!!again.length && <p className="forge-note" data-movie-revision-again>{t('wizards.movie.plan.revise.again', { scenes: again.join(', ') })}</p>}
    {musicAgain && <p className="forge-note">{t('wizards.movie.plan.rewrite.music')}</p>}
    {revision.warnings.map((w, n) => <p key={n} className="forge-note" data-movie-plan-warning>{w}</p>)}
    {blocked && <p className="error-message" role="alert">{blocked}</p>}
    <div className="wizards-row movie-button-group">
      <button type="button" className="action-button" data-movie-revision-accept disabled={!!blocked} title={blocked || undefined} onClick={onAccept}>{t('wizards.movie.plan.revise.accept')}</button>
      <button type="button" className="forge-ghost" data-movie-revision-reject onClick={onReject}>{t('wizards.movie.plan.revise.reject')}</button>
    </div>
  </div>;
}
