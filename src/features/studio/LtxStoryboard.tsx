import { useRef, type PointerEvent, type ReactNode } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { ContinuityPlan, ContinuityStep } from '../../lib/continuity';
import { cleanSegmentPrompt, moveBoundary, newGeneration, newSegment, segmentSnap, segmentsOf, segmentsSeconds, storyDefaultEpsilon, withSegments, type StorySegment } from '../../lib/ltxTimeline';
import { ReferenceThumbnail } from './ReferenceThumbnail';
import type { VideoRef } from './ReferencesPanel';
import './storyboard.css';

export interface LtxStoryboardProps {
  plan: ContinuityPlan; onChange: (plan: ContinuityPlan) => void; locked: boolean; running: boolean; nextIndex?: number;
  /** The dock prompt: the scene/style every generation starts from (an empty segment uses it alone). */
  mainPrompt: string; onMainPrompt?: (value: string) => void;
  /** The References overlay's media; images can be pinned to a segment's first/last frame. */
  refs: VideoRef[]; onRefs?: (refs: VideoRef[]) => void; onOpenReferences?: () => void;
  /** First/last frame file names from References (first frame: generation 1 only). */
  frames?: { first?: string; last?: string };
  /** Enable switch, run buttons and the chunk/session settings, owned by the planner. */
  toggle: ReactNode; actions: ReactNode; settings: ReactNode; /** Join clips for this session's exports. */ join?: ReactNode;
}

const hue = (k: number) => String(k % 6);
const fmt = (n: number) => n.toFixed(n % 1 ? (Math.round(n * 10) === n * 10 ? 1 : 2) : 0);
const dot = ' · ';

/** LTX storyboard: a whole-story timeline, one card per generation (a Continuity step) with resizable prompt segments, and the References media beside it. */
export function LtxStoryboard({ plan, onChange, locked, running, nextIndex, mainPrompt, onMainPrompt, refs, onRefs, onOpenReferences, frames, toggle, actions, settings, join }: LtxStoryboardProps) {
  const { t } = useI18n();
  const cards = useRef<Record<string, HTMLLIElement | null>>({});
  const drag = useRef<{ step: string; k: number; x: number; width: number; total: number; base: StorySegment[] } | null>(null);
  const images = refs.filter(r => r.item.media === 'image' && r.item.path);
  const edit = (id: string, fn: (s: ContinuityStep) => ContinuityStep) => onChange({ ...plan, steps: plan.steps.map(s => s.id === id ? fn(s) : s) });
  const segs = (s: ContinuityStep, fn: (list: StorySegment[]) => StorySegment[]) => edit(s.id, x => withSegments(x, fn(segmentsOf(x))));
  const genName = (i: number) => t('studio.run.story.generation', { n: String(i + 1) });
  const segName = (i: number, k: number) => `${genName(i)} · ${t('studio.run.ltxTimeline.segment', { n: String(k + 1) })}`;
  const origin = (i: number): string => i === 0
    ? (plan.source && plan.source.kind !== 'video' ? t('studio.run.story.continuesCheckpoint', { id: plan.source.clipId.slice(0, 12) }) : t('studio.run.story.take'))
    : t('studio.run.story.continues', { n: String(i) });
  const status = (step: ContinuityStep, i: number) => step.clipId ? 'done' : running && nextIndex === i ? 'running' : 'planned';
  const statusText = (step: ContinuityStep, i: number) => ({ done: t('studio.run.story.done'), running: t('studio.run.running'), planned: t('studio.run.cont.planned') })[status(step, i)];
  const total = plan.steps.reduce((sum, s) => sum + segmentsSeconds(segmentsOf(s)), 0);
  const pinnedAt = (path: string) => plan.steps.flatMap((s, i) => segmentsOf(s).flatMap((g, k) => g.guide?.path === path ? [{ i, k, at: g.guide.at }] : []));
  const setRef = (path: string, patch: Partial<VideoRef>) => onRefs?.(refs.map(r => r.item.path === path ? { ...r, ...patch } : r));
  const startDrag = (e: PointerEvent<HTMLElement>, step: ContinuityStep, k: number) => {
    const bar = e.currentTarget.closest('.story-segbar'); if (!bar || locked || step.clipId) return;
    e.preventDefault();
    const list = segmentsOf(step);
    drag.current = { step: step.id, k, x: e.clientX, width: bar.getBoundingClientRect().width || 1, total: segmentsSeconds(list), base: list };
    e.currentTarget.setPointerCapture?.(e.pointerId);
  };
  const moveDrag = (e: PointerEvent<HTMLElement>) => {
    const d = drag.current; if (!d) return;
    const step = plan.steps.find(s => s.id === d.step); if (!step) return;
    edit(step.id, x => withSegments(x, moveBoundary(d.base, d.k, (e.clientX - d.x) / d.width * d.total)));
  };
  const endDrag = () => { drag.current = null; };

  return <div className="story" data-story>
    <div className="story-toolbar">{toggle}<div className="story-run">{actions}</div></div>

    <section className="story-main" aria-labelledby="story-main-label">
      <label className="story-main-prompt"><span id="story-main-label" className="story-label">{t('studio.run.story.mainPrompt')}</span>
        <textarea data-story-main-prompt rows={3} value={mainPrompt} disabled={locked || !onMainPrompt} placeholder={t('studio.run.story.mainPromptPlaceholder')} onChange={e => onMainPrompt?.(e.target.value)} />
        <small>{t('studio.run.story.mainPromptHint')}</small></label>
    </section>

    <section className="story-overview" aria-label={t('studio.run.story.overview')} data-story-overview>
      <div className="story-overview-head"><span className="story-label">{t('studio.run.story.overview')}</span>
        <small>{t('studio.run.story.overviewTotal', { seconds: fmt(total), n: String(plan.steps.length) })}</small></div>
      {plan.steps.length > 0 && <>
        <div className="story-track">{plan.steps.map((step, i) => {
          const list = segmentsOf(step), sec = segmentsSeconds(list);
          return <button type="button" key={step.id} className="story-track-gen" data-state={status(step, i)} style={{ flexGrow: sec }} title={`${genName(i)} · ${t('studio.run.story.secondsShort', { seconds: fmt(sec) })} · ${statusText(step, i)}`}
            aria-label={`${genName(i)} · ${t('studio.run.story.secondsShort', { seconds: fmt(sec) })} · ${statusText(step, i)}`} onClick={() => { const card = cards.current[step.id]; card?.scrollIntoView?.({ block: 'nearest', behavior: 'smooth' }); card?.querySelector<HTMLTextAreaElement>('textarea')?.focus(); }}>
            <span className="story-track-label">{i + 1}{status(step, i) === 'done' ? ' ✓' : ''}</span>
            <span className="story-track-segs" aria-hidden="true">{list.map((s, k) => <span key={s.id} data-ltx-hue={hue(k)} style={{ flexGrow: s.seconds }} />)}</span>
          </button>;
        })}</div>
        <div className="story-ruler" aria-hidden="true"><span>{t('studio.run.story.secondsShort', { seconds: '0' })}</span>{plan.steps.map((step, i) => {
          const at = plan.steps.slice(0, i + 1).reduce((sum, s) => sum + segmentsSeconds(segmentsOf(s)), 0);
          return <span key={step.id} style={{ left: `${total ? at / total * 100 : 0}%` }}>{t('studio.run.story.secondsShort', { seconds: fmt(at) })}</span>;
        })}</div>
      </>}
    </section>

    <div className="story-body">
      <div className="story-cards-col">
        {plan.steps.length === 0 && <p className="story-empty">{t('studio.run.story.empty')}</p>}
        <ol className="story-cards">{plan.steps.map((step, i) => {
          const list = segmentsOf(step), done = !!step.clipId, frozen = locked || done, relay = list.length >= 2, sec = segmentsSeconds(list);
          return <li key={step.id} ref={el => { cards.current[step.id] = el; }} className="story-card" data-step={i} data-done={done} data-state={status(step, i)} data-story-card>
            <header className="story-card-head">
              <span className="story-badge">{i + 1}</span>
              <div className="story-card-title"><strong>{genName(i)}</strong><small>{[origin(i), t('studio.run.story.secondsShort', { seconds: fmt(sec) }), relay ? t('studio.run.story.relayCount', { n: String(list.length) }) : t('studio.run.story.single')].join(dot)}</small></div>
              <span className="story-pill" data-state={status(step, i)}>{statusText(step, i)}{done && <code>{step.clipId!.slice(0, 12)}</code>}</span>
              <button type="button" className="story-icon" aria-label={t('studio.run.story.removeGeneration')} title={t('studio.run.story.removeGeneration')} disabled={locked} onClick={() => onChange({ ...plan, steps: plan.steps.filter(x => x.id !== step.id) })}>✕</button>
            </header>
            <div className="story-segbar" role="group" aria-label={t('studio.run.story.segmentBar', { n: String(i + 1) })} onPointerMove={moveDrag} onPointerUp={endDrag} onPointerCancel={endDrag}>
              {list.map((s, k) => <span key={s.id} className="story-segbar-seg" data-ltx-hue={hue(k)} style={{ flexGrow: s.seconds }} title={`${k + 1} · ${t('studio.run.story.secondsShort', { seconds: fmt(s.seconds) })}`}>
                <span>{`${k + 1}${dot}${t('studio.run.story.secondsShort', { seconds: fmt(s.seconds) })}`}</span>
                {k < list.length - 1 && <span role="separator" aria-orientation="vertical" tabIndex={frozen ? -1 : 0} className="story-handle" data-story-handle={k}
                  aria-label={t('studio.run.story.resize', { a: String(k + 1), b: String(k + 2) })} aria-valuemin={0} aria-valuemax={sec} aria-valuenow={list.slice(0, k + 1).reduce((n, x) => n + x.seconds, 0)} aria-disabled={frozen}
                  onPointerDown={e => startDrag(e, step, k)}
                  onKeyDown={e => { if (frozen || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return; e.preventDefault(); segs(step, l => moveBoundary(l, k, e.key === 'ArrowLeft' ? -segmentSnap : segmentSnap)); }} />}
              </span>)}
            </div>
            <ul className="story-segments">{list.map((s, k) => {
              const inherits = !s.prompt.trim(), first = i === 0 && k === 0;
              const missing = s.guide && !images.some(g => g.item.path === s.guide!.path);
              return <li key={s.id} className="story-segment" data-story-segment={k}>
                <span className="story-seg-index" data-ltx-hue={hue(k)} aria-hidden="true">{k + 1}</span>
                <div className="story-seg-prompt">
                  <textarea rows={3} maxLength={4000} disabled={frozen} value={s.prompt} aria-label={`${segName(i, k)}: ${t('studio.run.ltxTimeline.prompt')}`}
                    placeholder={first && mainPrompt.trim() ? `${t('studio.run.story.inherits')}: ${mainPrompt.trim()}` : t(first ? 'studio.run.story.firstPlaceholder' : 'studio.run.story.segmentPlaceholder')}
                    onChange={e => segs(step, l => l.map(x => x.id === s.id ? { ...x, prompt: cleanSegmentPrompt(e.target.value) } : x))} />
                  {inherits && <small className="story-inherit" data-story-inherits>{t('studio.run.story.inheritsNote')}</small>}
                </div>
                <div className="story-seg-side">
                  <label className="story-field"><span>{t('studio.run.ltxTimeline.seconds')}</span>
                    <input type="number" min={0.1} max={60} step={segmentSnap} disabled={frozen} value={s.seconds} aria-label={`${segName(i, k)}: ${t('studio.run.ltxTimeline.seconds')}`}
                      onChange={e => { const n = Number(e.target.value); if (Number.isFinite(n) && n >= 0.1 && n <= 60) segs(step, l => l.map(x => x.id === s.id ? { ...x, seconds: n } : x)); }} /></label>
                  <label className="story-field" data-story-guide><span>{t('studio.run.story.guide')}</span>
                    <select data-story-guide-image disabled={frozen} value={s.guide?.path ?? ''} aria-label={`${segName(i, k)}: ${t('studio.run.story.guide')}`}
                      onChange={e => segs(step, l => l.map(x => { if (x.id !== s.id) return x; const { guide, ...rest } = x; void guide; return e.target.value ? { ...rest, guide: { path: e.target.value, at: x.guide?.at ?? 'start' as const } } : rest; }))}>
                      <option value="">{t('studio.run.story.guideNone')}</option>
                      {missing && <option value={s.guide!.path}>{s.guide!.path.split(/[\\/]/).pop()}</option>}
                      {images.map(g => <option key={g.item.path} value={g.item.path}>{g.item.name}</option>)}
                    </select></label>
                  {s.guide && <div className="story-seg-at" role="group" aria-label={`${segName(i, k)}: ${t('studio.run.story.guideAt')}`}>
                    {(['start', 'end'] as const).map(at => <button key={at} type="button" className="wb-dock-action" data-story-guide-at={at} aria-pressed={s.guide!.at === at} disabled={frozen}
                      onClick={() => segs(step, l => l.map(x => x.id === s.id && x.guide ? { ...x, guide: { ...x.guide, at } } : x))}>{t(at === 'start' ? 'studio.run.story.guideStart' : 'studio.run.story.guideEnd')}</button>)}
                  </div>}
                  {missing && <small role="status" className="story-warn">{t('studio.run.story.guideMissing')}</small>}
                  <div className="story-seg-tools">
                    <button type="button" className="story-icon" aria-label={t('studio.run.ltxTimeline.up')} title={t('studio.run.ltxTimeline.up')} disabled={frozen || k === 0} onClick={() => segs(step, l => { const c = [...l]; [c[k - 1], c[k]] = [c[k], c[k - 1]]; return c; })}>↑</button>
                    <button type="button" className="story-icon" aria-label={t('studio.run.ltxTimeline.down')} title={t('studio.run.ltxTimeline.down')} disabled={frozen || k === list.length - 1} onClick={() => segs(step, l => { const c = [...l]; [c[k + 1], c[k]] = [c[k], c[k + 1]]; return c; })}>↓</button>
                    <button type="button" className="story-icon" aria-label={t('studio.run.ltxTimeline.remove')} title={t('studio.run.ltxTimeline.remove')} disabled={frozen || list.length <= 1} onClick={() => segs(step, l => l.filter(x => x.id !== s.id))}>✕</button>
                  </div>
                </div>
              </li>;
            })}</ul>
            <footer className="story-card-foot">
              <button type="button" className="wb-dock-action" data-story-add-segment disabled={frozen || list.length >= 32} onClick={() => segs(step, l => [...l, newSegment()])}>{t('studio.run.ltxTimeline.add')}</button>
              <small data-story-total>{t('studio.run.story.total', { seconds: fmt(sec) })}</small>
            </footer>
          </li>;
        })}</ol>
        <button type="button" className="wb-dock-action story-add" data-story-add disabled={locked || plan.steps.length >= 50} onClick={() => onChange({ ...plan, steps: [...plan.steps, newGeneration()] })}>{t('studio.run.story.addGeneration')}</button>
      </div>

      <aside className="story-side">
        <section className="story-panel" data-story-references aria-labelledby="story-refs-label">
          <div className="story-panel-head"><span id="story-refs-label" className="story-label">{t('studio.run.story.references')}</span>
            {onOpenReferences && <button type="button" className="wb-dock-action" data-story-open-references aria-haspopup="dialog" onClick={onOpenReferences}>{t('studio.run.story.editReferences')}</button>}</div>
          {(frames?.first || frames?.last) && <ul className="story-frames">
            {frames.first && <li><span>{t('studio.run.story.firstFrame')}</span><code title={frames.first}>{frames.first}</code></li>}
            {frames.last && <li><span>{t('studio.run.story.lastFrame')}</span><code title={frames.last}>{frames.last}</code></li>}
          </ul>}
          {images.length === 0 ? <p className="story-muted">{t('studio.run.story.noReferences')}</p> : <ul className="story-refs">{images.map(r => {
            const pins = pinnedAt(r.item.path!);
            return <li key={r.item.path} className="story-ref" data-story-ref={r.item.name}>
              <span className="story-ref-thumb"><ReferenceThumbnail reference={r} /></span>
              <div className="story-ref-info">
                <strong title={r.item.path}>{r.item.name}</strong>
                <small>{pins.length ? pins.map(p => t('studio.run.story.pinned', { g: String(p.i + 1), s: String(p.k + 1), at: t(p.at === 'start' ? 'studio.run.story.guideStart' : 'studio.run.story.guideEnd') })).join(' · ') : t('studio.run.story.unpinned', { seconds: fmt(r.second) })}</small>
                <div className="story-ref-fields">
                  {!pins.length && <label className="story-field"><span>{t('studio.run.video.refSecond')}</span>
                    <input type="number" min={0} max={60} step={0.1} value={r.second} disabled={locked || !onRefs} aria-label={t('studio.run.video.refSecondOf', { name: r.item.name })}
                      onChange={e => setRef(r.item.path!, { second: Math.min(60, Math.max(0, Number(e.target.value) || 0)) })} /></label>}
                  <label className="story-field"><span>{t('studio.run.video.refStrength')}</span>
                    <input type="number" min={0} max={1} step={0.05} value={r.strength} disabled={locked || !onRefs} aria-label={t('studio.run.video.refStrengthOf', { name: r.item.name })}
                      onChange={e => setRef(r.item.path!, { strength: Math.min(1, Math.max(0, Number(e.target.value) || 0)) })} /></label>
                </div>
              </div>
            </li>;
          })}</ul>}
          <small className="story-muted">{t('studio.run.story.referencesHint')}</small>
        </section>
        <section className="story-panel" aria-labelledby="story-settings-label">
          <span id="story-settings-label" className="story-label">{t('studio.run.story.settings')}</span>
          <label className="story-field"><span>{t('studio.run.ltxTimeline.epsilon')}</span>
            <input type="number" data-story-epsilon aria-label={t('studio.run.ltxTimeline.epsilon')} min={0.0001} max={0.99} step={0.001} disabled={locked} value={plan.ltxEpsilon ?? storyDefaultEpsilon}
              onChange={e => { const n = Number(e.target.value); if (Number.isFinite(n) && n >= 0.0001 && n <= 0.99) onChange({ ...plan, ltxEpsilon: n }); }} />
            <small>{t('studio.run.ltxTimeline.epsilonHint')}</small></label>
          {settings}
        </section>
        {join && <section className="story-panel" data-story-join>{join}</section>}
        <p className="story-muted" data-cont-ltx-note>{t('studio.run.story.hint')}</p>
      </aside>
    </div>
  </div>;
}
