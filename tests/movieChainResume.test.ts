import test from 'node:test';
import assert from 'node:assert/strict';
import { completeItem, failItem, manifestProblem, newMovie, setBrief, setRemake, setRender, setSceneInputs, type MovieManifest } from '../src/lib/movieManifest.ts';
import { applyPlan } from '../src/lib/movieStory.ts';
import { chainHandoff, chainOf } from '../src/lib/movieChainRun.ts';
import { chainResume, chainStart, resumeSessions, type ChainClips } from '../src/lib/movieChainResume.ts';
import { nextStep } from '../src/lib/continuity.ts';
import { movieSize } from '../src/lib/movieRender.ts';
import { canApplySceneStep, captureSceneSubmission, nextMovieStep, pendingTargetShot } from '../src/lib/movieRun.ts';
import { previewMovieRun } from '../src/lib/movieRunPreview.ts';
import type { H3Clip } from '../src/lib/jobs.ts';

const model = { name: 'h3.safetensors', path: '/m/h3' };
const src = (p: string) => p;
const shot = (title: string, continuous: boolean) => ({ title, prompt: `${title} action`, seconds: 5, continuous, dialogue: [] });
const SESSION = 'mm-movie-1-c1', size = movieSize('16:9', 'model', 'minimax-h3')!;
const out = (n: number) => `/data/out/raw/video/2026-12-28/s${n}.mp4`;
/** A chain of four finished scenes and a cut after it. */
const film = (): MovieManifest => [1, 2, 3, 4].reduce((m, n) => completeItem(m, `seg-${n}`, { outputId: out(n), seconds: 5 }),
  applyPlan(setBrief(newMovie('movie-1', 'F', 25, '16:9'), { story: 's' }), { lore: 'l', segments: [shot('A', false), shot('B', true), shot('C', true), shot('D', true), shot('E', false)] }));
const clip = (n: number, extra: Partial<H3Clip> = {}): H3Clip => ({ clipId: `c${n}`, parent: n > 1 ? `c${n - 1}` : null, frames: 124, completed: n, modeFamily: 'fl2va', ...size,
  export: { filename: `s${n}.mp4`, subfolder: 'raw/video/2026-12-28', type: 'output' }, ...extra });
const saved = (...change: H3Clip[]): ChainClips => new Map([[SESSION, [4, 3, 2, 1].map(n => change.find(c => c.clipId === `c${n}`) ?? clip(n))]]);
const resumeOf = (m: MovieManifest, clips: ChainClips, from?: number) => { const f = chainOf(m, 'seg-1')!; return chainResume(m, f.chain, f.index, clips, from); };
const kept = (...n: number[]) => n.map(k => ({ clipId: `c${k}`, modeFamily: 'fl2va' }));

test('a chain goes on from the clip before its first scene that has to be made', () => {
  const m = setRemake(film(), 'seg-3', true), f = chainOf(m, 'seg-1')!;
  assert.deepEqual([chainStart(film(), f.chain), chainStart(m, f.chain), resumeSessions(m)], [-1, 2, [SESSION]]);
  assert.deepEqual(resumeOf(m, saved()), { from: 2, session: SESSION, kept: kept(1, 2) });
  // Another place can be asked for as long as every scene before it is finished.
  assert.deepEqual(resumeOf(m, saved(), 1), { from: 1, session: SESSION, kept: kept(1) });
  assert.equal(resumeOf(m, saved(), 3), undefined);
  assert.equal(resumeOf(m, saved(), 0), undefined);
  // A path as Windows writes it.
  const win = completeItem(m, 'seg-2', { outputId: 'D:\\out\\raw\\video\\2026-12-28\\s2.mp4' });
  assert.equal(resumeOf(win, saved(), 2)?.from, 2);
});

test('nothing is continued that the node pack would refuse or that is not the clip on the timeline', () => {
  const m = setRemake(film(), 'seg-3', true);
  const refused: [string, ChainClips][] = [
    ['no listing', new Map()],
    ['checkpoint deleted', new Map([[SESSION, [clip(1)]]])],
    ['first checkpoint deleted', new Map([[SESSION, [clip(2)]]])],
    ['another canvas', saved(clip(2, { width: size.width + 32 }))],
    ['another model family', saved(clip(2, { modeFamily: 'ref2va' }))],
    ['family not reported', saved(clip(2, { modeFamily: undefined }))],
    ['made from another first take', saved(clip(2, { parent: 'other' }))],
    ['the first take continues something itself', saved(clip(1, { parent: 'older' }))],
    ['only a temporary file', saved(clip(2, { export: { ...clip(2).export!, type: 'temp' } }))],
    ['a file whose name only ends the same', saved(clip(2, { export: { filename: '2.mp4', subfolder: '', type: 'output' } }))],
  ];
  for (const [why, clips] of refused) assert.equal(resumeOf(m, clips), undefined, why);
  // The movie changed since: another resolution, pictures added (REF2VA), or an automatic canvas nobody knows before the run.
  assert.equal(resumeOf(setRender(m, { resolution: '480p' }), saved()), undefined);
  const withPicture = setSceneInputs(m, 'seg-4', { refs: [{ path: '/p/anna.png', media: 'image', mediaMode: 'video', second: 0, strength: 1 }] });
  assert.equal(resumeOf(withPicture, saved()), undefined);
  assert.equal(resumeOf({ ...m, aspect: 'auto' }, saved()), undefined);
});

test('the session recorded with a result is used, also after the chain got another place in the film', () => {
  const base = setRemake(film(), 'seg-3', true);
  const m = completeItem(base, 'seg-2', { outputId: out(2), session: 'mm-movie-1-c7' });
  assert.deepEqual(resumeSessions(m), [SESSION, 'mm-movie-1-c7']);
  assert.equal(resumeOf(m, saved()), undefined);
  assert.equal(resumeOf(m, new Map([['mm-movie-1-c7', saved().get(SESSION)!]]))?.session, 'mm-movie-1-c7');
  assert.equal(manifestProblem(m), undefined);
  assert.match(manifestProblem(completeItem(base, 'seg-2', { outputId: out(2), session: '../x' })) ?? '', /bad revision entry/);
});

test('the hand-over pins the kept clips, so Generate starts with the changed scene', () => {
  const m = setRemake(film(), 'seg-3', true), f = chainOf(m, 'seg-1')!, resume = resumeOf(m, saved())!;
  const r = chainHandoff(m, f.chain, f.index, model, true, src, undefined, false, resume);
  assert.ok('handoff' in r);
  if (!('handoff' in r)) return;
  const { plan, shotIds } = r.handoff.continuity!;
  assert.deepEqual([shotIds, plan.steps.map(s => s.clipId)], [['seg-1', 'seg-2', 'seg-3', 'seg-4'], ['c1', 'c2', undefined, undefined]]);
  const next = nextStep(plan)!;
  assert.deepEqual([next.index, next.continuity.sourceId, next.continuity.session], [2, 'c2', SESSION]);
  // Without it the whole chain is made, as before.
  const whole = chainHandoff(m, f.chain, f.index, model, true, src);
  assert.ok('handoff' in whole && whole.handoff.continuity!.plan.steps.every(s => s.clipId === undefined));
});

test('the kept scenes count as complete, and a change to one of them drops a late result', () => {
  const m = setRemake(film(), 'seg-3', true), f = chainOf(m, 'seg-1')!, ctx = { defaultModel: model, toSrc: src };
  const sub = captureSceneSubmission(1, 0, m, new Map(), f.chain.ids, [5, 5, 5, 5], true, 'auto', true, ctx, SESSION, 2)!;
  assert.deepEqual([sub.session, sub.completedIds, pendingTargetShot(sub)], [SESSION, ['seg-1', 'seg-2'], { id: 'seg-3', stepIndex: 2 }]);
  assert.ok(canApplySceneStep(0, m, new Map(), sub, 'seg-3', 2, ctx));
  const edited = { ...m, items: m.items.map(i => i.id === 'seg-1' ? { ...i, revision: i.revision + 1 } : i) };
  assert.equal(canApplySceneStep(0, edited, new Map(), sub, 'seg-3', 2, ctx), null);
});

test('Make the movie and its preview agree on what is made again', () => {
  const m = setRemake(film(), 'seg-3', true);
  const caps = (clips: ChainClips) => ({ musicModel: false, canStitch: true, resume: (x: MovieManifest, c: Parameters<typeof chainResume>[1], n: number) => chainResume(x, c, n, clips) });
  assert.deepEqual(nextMovieStep(m, caps(saved())), { kind: 'scene', id: 'seg-1', chain: true, from: 2 });
  assert.deepEqual(nextMovieStep(m, caps(new Map())), { kind: 'scene', id: 'seg-1', chain: true });
  const steps = (clips: ChainClips) => previewMovieRun(m, { caps: caps(clips), musicSeconds: () => 1 }).steps.flatMap(s => s.kind === 'scene' ? [[s.ids, s.again, s.kept, s.seconds]] : []);
  const cont = 119 / 24, first = 124 / 24, r3 = (n: number) => Math.round(n * 1000) / 1000;
  assert.deepEqual(steps(saved()), [[['seg-3', 'seg-4'], 1, 2, r3(2 * cont)], [['seg-5'], 0, undefined, r3(first)]]);
  assert.deepEqual(steps(new Map())[0], [['seg-1', 'seg-2', 'seg-3', 'seg-4'], 3, undefined, r3(first + 3 * cont)]);
  // A failed scene still stops the run; it is not made again without being asked.
  assert.deepEqual(nextMovieStep(failItem(film(), 'seg-2'), caps(saved())), { kind: 'blocked', why: 'failed', id: 'seg-2' });
});
