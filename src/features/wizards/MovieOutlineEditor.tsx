import { useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { MovieManifest, SegmentLimits } from '../../lib/movieManifest';
import type { PlanMode } from '../../lib/movieStory';
import { transitionOf, type Outline, type Transition } from '../../lib/moviePlanSteps';
import { OUTLINE_LIMITS, canBeSeamless, editOutlineCast, editOutlineScene, outlineFixed, setOutlineTransition, snapSeconds } from '../../lib/movieOutlineEdit';

/** A length field: what is typed stays until the field is left, and only a length on the model's grid is taken on the way. */
function Seconds({ value, limits, disabled, title, label, onChange }: { value: number; limits: SegmentLimits; disabled: boolean; title?: string; label: string; onChange: (v: number) => void }) {
  const [typed, setTyped] = useState<string | null>(null);
  return <input type="number" data-movie-outline-seconds aria-label={label} title={title} min={limits.min} max={limits.max} step={limits.step ?? 0.1} disabled={disabled} value={typed ?? value}
    onChange={e => { setTyped(e.target.value); const v = Number(e.target.value); if (e.target.value && snapSeconds(v, limits) === v) onChange(v); }}
    onBlur={() => { const v = Number(typed); if (typed && Number.isFinite(v)) onChange(snapSeconds(v, limits)); setTyped(null); }}/>;
}

/** The outline as fields, shown until its first scene is written: story, style, cast, and each scene's title, length, transition and beat. */
export function MovieOutlineEditor({ outline, movie, mode, limits, onChange }: { outline: Outline; movie: MovieManifest; mode: PlanMode; limits: SegmentLimits; onChange: (o: Outline) => void }) {
  const { t } = useI18n();
  return <div className="movie-outline-edit" role="group" aria-label={t('wizards.movie.plan.outlineEdit')} data-movie-outline-edit>
    <p className="forge-note">{t('wizards.movie.plan.outlineEditHint')}</p>
    <label className="forge-field"><span>{t('wizards.movie.plan.lore')}</span>
      <textarea data-movie-outline-lore rows={5} maxLength={OUTLINE_LIMITS.lore} value={outline.plan.lore} onChange={e => onChange({ ...outline, plan: { ...outline.plan, lore: e.target.value } })}/></label>
    <label className="forge-field"><span>{t('wizards.movie.plan.outlineStyle')}</span>
      <textarea data-movie-outline-style rows={2} maxLength={OUTLINE_LIMITS.style} value={outline.style ?? ''} onChange={e => onChange({ ...outline, style: e.target.value })}/></label>
    {!!outline.cast.length && <ul className="movie-outline-cast is-edit" data-movie-outline-cast>{outline.cast.map((c, n) => <li key={n}>
      <input type="text" data-movie-outline-name aria-label={t('wizards.movie.plan.outlineName', { n: String(n + 1) })} maxLength={OUTLINE_LIMITS.name} value={c.name} onChange={e => onChange(editOutlineCast(outline, n, { name: e.target.value }))}/>
      <textarea data-movie-outline-look aria-label={t('wizards.movie.plan.outlineLook', { name: c.name || String(n + 1) })} rows={2} maxLength={OUTLINE_LIMITS.look} value={c.look} onChange={e => onChange(editOutlineCast(outline, n, { look: e.target.value }))}/>
    </li>)}</ul>}
    <ol className="movie-outline-scenes" data-movie-outline-scenes>{outline.plan.segments.map((s, n) => {
      const fixed = outlineFixed(movie, mode, n), why = fixed ? t('wizards.movie.plan.outlineFixed') : undefined, seam = canBeSeamless(movie, n);
      return <li key={n} data-movie-outline-scene={n + 1}>
        <div className="wizards-row">
          <input type="text" data-movie-outline-title aria-label={t('wizards.movie.plan.segTitle')} maxLength={OUTLINE_LIMITS.title} value={s.title} onChange={e => onChange(editOutlineScene(outline, n, { title: e.target.value }))}/>
          <Seconds value={s.seconds} limits={limits} disabled={fixed} title={why} label={t('wizards.movie.plan.segSeconds')} onChange={seconds => onChange(editOutlineScene(outline, n, { seconds }))}/>
          {n > 0 && <select data-movie-outline-transition aria-label={t('wizards.movie.plan.outlineTransition')} title={why} disabled={fixed} value={transitionOf(s, n)} onChange={e => onChange(setOutlineTransition(outline, n, e.target.value as Exclude<Transition, 'first'>))}>
            <option value="seamless" disabled={!seam} title={seam ? undefined : t('wizards.movie.shot.ltxSeamless')}>{t('wizards.movie.transition.seamless')}</option>
            <option value="cut">{t('wizards.movie.transition.cut')}</option>
            <option value="blend">{t('wizards.movie.transition.blend', { seconds: String(s.blend ?? 1) })}</option>
          </select>}
        </div>
        <textarea data-movie-outline-beat aria-label={t('wizards.movie.plan.segPrompt')} rows={2} maxLength={OUTLINE_LIMITS.beat} value={s.prompt} onChange={e => onChange(editOutlineScene(outline, n, { prompt: e.target.value }))}/>
      </li>; })}</ol>
  </div>;
}
