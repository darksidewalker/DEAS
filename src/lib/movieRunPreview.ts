/**
 * Movie Maker run preview (UX-22d7d): every step *Make the movie* will take from the movie as it is now, before anything starts. The list
 * is not a second set of rules: it walks `nextMovieStep` and records each step as made, so preview and run cannot disagree.
 */
import { assemblyPlan } from './movieAssemble.ts';
import { chains } from './movieChains.ts';
import { completeItem, setMusicFile, type MovieManifest } from './movieManifest.ts';
import { nextMovieStep, type MovieRunCaps, type MovieStep } from './movieRun.ts';
import { actualSeconds } from './movieStory.ts';

export type RunPreviewStep =
  /** One scene, or the scenes of a seamless chain that are made together. `again`: finished ones that are made again with it; `kept`: finished ones before them that keep their clips. */
  | { kind: 'scene'; ids: string[]; seconds: number; again: number; kept?: number }
  | { kind: 'film'; clips: number; seconds?: number }
  | { kind: 'music'; seconds: number }
  | { kind: 'mix'; seconds?: number };
/** Why a step could not start, as an i18n key with an optional detail. */
export interface RunRefusal { key: string; detail?: string }
export type RunPreviewEnd = { kind: 'done' } | { kind: 'blocked'; why: Extract<MovieStep, { kind: 'blocked' }>['why']; id?: string } | ({ kind: 'refused'; ids: string[] } & RunRefusal);
export interface RunPreview { steps: RunPreviewStep[]; end: RunPreviewEnd }
export interface RunPreviewEnv {
  caps: MovieRunCaps;
  /** Length a generated track is made for (`movieMusic.ts::musicSeconds`; passed in because that module needs the webview). */
  musicSeconds: (m: MovieManifest) => number;
  /** The refusal the real hand-over of this step would give, if any. */
  refusal?: (step: Extract<MovieStep, { kind: 'scene' | 'music' }>, m: MovieManifest) => RunRefusal | undefined;
}
const round = (n: number) => Math.round(n * 1000) / 1000;

export function previewMovieRun(movie: MovieManifest, env: RunPreviewEnv): RunPreview {
  const steps: RunPreviewStep[] = [];
  let m = movie;
  // Each step finishes at least one item; the bound only guards against a rule that would never settle.
  for (let n = 0; n < movie.items.length + 4; n += 1) {
    const step = nextMovieStep(m, env.caps);
    if (step.kind === 'done') return { steps, end: { kind: 'done' } };
    if (step.kind === 'blocked') return { steps, end: { kind: 'blocked', why: step.why, ...(step.id ? { id: step.id } : {}) } };
    const refused = step.kind === 'scene' || step.kind === 'music' ? env.refusal?.(step, m) : undefined;
    const path = (id: string, ext = 'mp4') => `preview-${n}-${id}.${ext}`;
    if (step.kind === 'scene') {
      const kept = step.from ?? 0, ids = ((step.chain ? chains(m).find(c => c.ids[0] === step.id)?.ids : undefined) ?? [step.id]).slice(kept);
      if (refused) return { steps, end: { kind: 'refused', ids, ...refused } };
      const items = ids.map(id => m.items.find(i => i.id === id)!);
      const lengths = items.map((i, k) => actualSeconds(m, i, k + kept > 0));
      steps.push({ kind: 'scene', ids, seconds: round(lengths.reduce((a, s) => a + s, 0)), again: items.filter(i => i.state === 'done' && !i.remake).length, ...(kept ? { kept } : {}) });
      ids.forEach((id, k) => { m = completeItem(m, id, { outputId: path(id), seconds: lengths[k] }); });
    } else if (step.kind === 'film') {
      const plan = assemblyPlan(m);
      if (!plan.ok) return { steps, end: { kind: 'blocked', why: 'failed' } };
      const length = plan.expectedSeconds !== undefined ? { seconds: plan.expectedSeconds } : {};
      steps.push({ kind: 'film', clips: plan.clips.length, ...length });
      m = completeItem(m, 'final', { outputId: path('final'), ...length });
    } else if (step.kind === 'music') {
      if (refused) return { steps, end: { kind: 'refused', ids: [], ...refused } };
      const seconds = env.musicSeconds(m), file = path('music', 'flac');
      steps.push({ kind: 'music', seconds });
      m = setMusicFile(m, file);
      m = completeItem(m, m.items.find(i => i.kind === 'music')!.id, { outputId: file, seconds });
    } else {
      const film = m.items.find(i => i.id === 'final'), seconds = film?.revisions.find(r => r.n === film.revision)?.result?.seconds;
      steps.push({ kind: 'mix', ...(seconds !== undefined ? { seconds } : {}) });
      m = completeItem(m, m.items.find(i => i.kind === 'score')!.id, { outputId: path('score') });
    }
  }
  return { steps, end: { kind: 'blocked', why: 'failed' } };
}
