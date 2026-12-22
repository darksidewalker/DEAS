import test from 'node:test';
import assert from 'node:assert/strict';
import { addMedia, addScene, assignMedia, completeItem, manifestProblem, newMovie, removeScene, setEverywhere, setSceneInputs, setShotLoras, setShotModel, setShotSampling, setTransition, type MovieManifest } from '../src/lib/movieManifest.ts';
import { chains } from '../src/lib/movieChains.ts';
import { shotHandoff } from '../src/lib/movieSegments.ts';
import { chainHandoff } from '../src/lib/movieChainRun.ts';
import { assembleMovie, assemblyPlan, type AssembleDeps } from '../src/lib/movieAssemble.ts';
import { previewMovieRun } from '../src/lib/movieRunPreview.ts';
import { applyPlan, planRows, sceneActualSeconds, withoutPlanPlacements } from '../src/lib/movieStory.ts';
import { existingSceneContext, outlineRequest, parseOutline, sceneRequest } from '../src/lib/moviePlanSteps.ts';
import { segmentLimits } from '../src/lib/movieStory.ts';
import { videoFrames } from '../src/lib/videoIntent.ts';

const h3 = { name: 'h3.safetensors', path: '/m/h3' }, ltx = { name: 'ltx-2.5-distilled.safetensors', path: '/m/ltx', family: 'ltx-2.5' };
const src = (p: string) => `src:${p}`;
const env = { resolveModel: (n: string) => [h3, ltx].find(x => x.name === n), hasLora: (n: string, f?: string) => n === (f ? 'ltx-lora' : 'h3-lora') };
const three = (): MovieManifest => [5, 5, 5].reduce((m, s) => addScene(m, s), newMovie('m1', 'F'));
const by = (m: MovieManifest, id: string) => m.items.find(i => i.id === id)!;
const key = (path: string, second: number, strength = 1) => ({ path, media: 'image' as const, mediaMode: 'video' as const, second, strength });
const withLtx = (m = three()) => setShotModel(m, 'seg-2', ltx.name, 'ltx-2.5');

test('an LTX model makes the scene a take of its own: seams around it become cuts, H3 settings go, H3 brings nothing back', () => {
  let m = setTransition(setTransition(three(), 'seg-2', 'seamless'), 'seg-3', 'seamless');
  m = setShotSampling(setShotLoras(m, 'seg-2', [{ name: 'h3-lora', strength: 1 }]), 'seg-2', { steps: 12 });
  m = withLtx(m);
  assert.deepEqual([by(m, 'seg-2').family, by(m, 'seg-2').continuous, by(m, 'seg-3').continuous, by(m, 'seg-2').loras, by(m, 'seg-2').sampling], ['ltx-2.5', false, false, undefined, undefined]);
  assert.deepEqual(chains(m).map(c => c.ids), [['seg-1'], ['seg-2'], ['seg-3']]);
  assert.equal(manifestProblem(m), undefined);
  assert.throws(() => setTransition(m, 'seg-2', 'seamless'), /MiniMax H3/);
  assert.throws(() => setTransition(m, 'seg-3', 'seamless'), /MiniMax H3/);
  assert.equal(setTransition(m, 'seg-3', 'blend', 1).items.find(i => i.id === 'seg-3')!.blend, 1);
  const back = by(setShotModel(m, 'seg-2', null), 'seg-2');
  assert.deepEqual([back.model, back.family], [undefined, undefined]);
  assert.match(manifestProblem({ ...m, items: m.items.map(i => i.id === 'seg-2' ? { ...i, model: undefined } : i) })!, /bad shot family/);
});

test('removing the H3 head of a chain behind an LTX scene, or a plan that joins seamlessly, leaves a cut', () => {
  let m = addScene(withLtx(), 5);
  m = setTransition(m, 'seg-4', 'seamless');
  assert.equal(by(removeScene(m, 'seg-3'), 'seg-4').continuous, false);
  const seg = (title: string) => ({ title, prompt: title, seconds: 5, continuous: true, dialogue: [] });
  const planned = applyPlan(withLtx(), { lore: '', segments: [seg('a'), seg('b'), seg('c')] });
  assert.deepEqual([by(planned, 'seg-2').family, by(planned, 'seg-2').continuous, by(planned, 'seg-3').continuous], ['ltx-2.5', false, false]);
});

test('LTX lengths follow the frame rule Generate submits', () => {
  for (const s of [2, 3.5, 5, 10, 15]) assert.equal(sceneActualSeconds({ seconds: s, family: 'ltx-2' }, false), videoFrames('ltx-2', s, 24) / 24);
});

test('the hand-over: LTX model, frames, the movie canvas, 24 fps and the variant\'s own sampling; LoRAs are checked for its family', () => {
  let m = setSceneInputs(withLtx(), 'seg-2', { first: { path: '/in/a.png', media: 'image' } });
  m = setShotLoras(m, 'seg-2', [{ name: 'ltx-lora', strength: 1 }]);
  const r = shotHandoff(m, 'seg-2', h3, true, src, env), first = shotHandoff(m, 'seg-1', h3, true, src, env);
  assert.ok('handoff' in r && 'handoff' in first);
  assert.deepEqual([r.handoff.pipeline, r.handoff.model, r.handoff.fps, r.handoff.seconds, r.handoff.frames?.first?.path, r.handoff.loras], ['i2v', { name: ltx.name, path: ltx.path }, 24, 5, '/in/a.png', [{ name: 'ltx-lora', strength: 1 }]]);
  assert.deepEqual(r.handoff.sampling, { steps: 8, cfg: 1, sampler: 'euler', scheduler: 'linear_quadratic' });
  assert.deepEqual(r.handoff.size, first.handoff.size);
  assert.equal(first.handoff.fps, undefined);
  assert.deepEqual(shotHandoff(setShotLoras(m, 'seg-2', [{ name: 'h3-lora', strength: 1 }]), 'seg-2', h3, true, src, env), { blocked: 'wizards.movie.shot.loraMissing', detail: 'h3-lora' });
  // The same file name found as another family is not the chosen model.
  assert.deepEqual(shotHandoff(m, 'seg-2', h3, true, src, { ...env, resolveModel: () => h3 }), { blocked: 'wizards.movie.shot.modelMissing', detail: ltx.name });
});

test('what an LTX scene cannot do yet is refused with its reason, also in the run preview', () => {
  const m = withLtx();
  const refused = (x: MovieManifest, track?: { path: string; seconds: number }) => { const r = shotHandoff(x, 'seg-2', h3, true, src, env, track); return 'blocked' in r ? r.blocked : ''; };
  assert.equal(refused(setSceneInputs(m, 'seg-2', { refs: [{ path: '/in/a.mp4', media: 'video', mediaMode: 'video', second: 0, strength: 1 }] })), 'wizards.movie.shot.ltxInputs');
  assert.equal(refused(setSceneInputs(m, 'seg-2', { refs: Array.from({ length: 9 }, (_, n) => key(`/in/${n}.png`, n / 2)) })), 'wizards.movie.shot.ltxInputs');
  assert.equal(refused({ ...m, aspect: 'auto' }), 'wizards.movie.shot.ltxAspect');
  assert.equal(refused(m, { path: '/t.flac', seconds: 60 }), 'wizards.movie.shot.ltxAudio');
  assert.deepEqual(chainHandoff(m, { ids: ['seg-1', 'seg-2'] }, 0, h3, true, src, env), { blocked: 'wizards.movie.shot.ltxSeamless' });
  const p = previewMovieRun(m, { caps: { musicModel: true, canStitch: true }, musicSeconds: () => 1 });
  assert.deepEqual(p.steps.map(s => s.seconds), [124 / 24, 121 / 24, 124 / 24, 369 / 24].map(n => Math.round(n * 1000) / 1000));
});

test('frames, keyframes at their second and the source clip go over together, with an explicit source strength', () => {
  const pic = (path: string) => ({ path, media: 'image' as const });
  const m = setSceneInputs(withLtx(), 'seg-2', { first: pic('/in/a.png'), last: pic('/in/z.png'), refs: [key('/in/k.png', 2.5, 0.6)], source: { path: '/in/c.mp4', media: 'video' }, sourceStrength: 0.4 });
  const r = shotHandoff(m, 'seg-2', h3, true, src, env);
  assert.ok('handoff' in r);
  const h = r.handoff;
  assert.deepEqual([h.pipeline, h.mixed, h.sourceVideo?.path, h.sourceStrength, h.frames?.first?.path, h.frames?.last?.path, h.videoRefs?.map(x => [x.path, x.second, x.strength])],
    ['v2v', true, '/in/c.mp4', 0.4, '/in/a.png', '/in/z.png', [['/in/k.png', 2.5, 0.6]]]);
  // Without a value of its own the scene says 1, so whatever Generate was left at never decides.
  const plain = shotHandoff(setSceneInputs(m, 'seg-2', { source: { path: '/in/c.mp4', media: 'video' } }), 'seg-2', h3, true, src, env);
  assert.ok('handoff' in plain && plain.handoff.sourceStrength === 1);
  const keys = shotHandoff(setSceneInputs(m, 'seg-2', { refs: [key('/in/k.png', 0)] }), 'seg-2', h3, true, src, env);
  assert.ok('handoff' in keys && keys.handoff.pipeline === 'ref2v' && keys.handoff.sourceStrength === undefined);
  const bad = (inputs: object) => manifestProblem({ ...m, items: m.items.map(i => i.id === 'seg-2' ? { ...i, inputs } : i) });
  assert.match(bad({ sourceStrength: 0.5 })!, /source strength/);
  assert.match(bad({ source: { path: '/in/c.mp4', media: 'video' }, sourceStrength: 1.5 })!, /source strength/);
});

test('H3 references never turn into LTX keyframes or back; frames stay, and the media kept in every scene return with H3', () => {
  let m = setEverywhere(addMedia(three(), [{ path: '/in/anna.png', media: 'image' }]), '/in/anna.png', true).movie;
  m = withLtx(m);
  assert.equal(by(m, 'seg-2').inputs, undefined);
  m = setSceneInputs(m, 'seg-2', { last: { path: '/in/z.png', media: 'image' }, refs: [key('/in/k.png', 1)] });
  const other = setShotModel(m, 'seg-2', 'ltx-2.3.safetensors', 'ltx-2');
  assert.deepEqual(by(other, 'seg-2').inputs, by(m, 'seg-2').inputs, 'LTX 2.5 to 2.3 keeps everything');
  assert.deepEqual(by(setShotModel(m, 'seg-2', null), 'seg-2').inputs?.refs?.map(r => r.path), ['/in/anna.png', '/in/z.png']);
});

test('a keyframe the user set survives label edits in the media pool and a new plan', () => {
  let m = addMedia(withLtx(), [{ path: '/in/k.png', media: 'image', placedBy: 'plan' }]);
  m = setSceneInputs(m, 'seg-2', { first: { path: '/in/a.png', media: 'image' }, refs: [key('/in/k.png', 2, 0.5)] });
  const edited = assignMedia(m, '/in/k.png', ['seg-1', 'seg-2'], 'reference', 'place');
  assert.deepEqual([edited.refused, by(edited.movie, 'seg-2').inputs], [[], by(m, 'seg-2').inputs]);
  assert.equal(by(edited.movie, 'seg-1').inputs?.refs?.[0].label, 'place');
  assert.deepEqual(withoutPlanPlacements(m, { replan: true, rePlaceMine: true }).items.find(i => i.id === 'seg-2')!.inputs?.refs, by(m, 'seg-2').inputs!.refs);
  assert.equal(by(assignMedia(m, '/in/k.png', []).movie, 'seg-2').inputs?.refs, undefined);
});

test('reference media stay out of LTX scenes and are named as left out', () => {
  const m = addMedia(withLtx(), [{ path: '/in/anna.png', media: 'image' }]);
  const one = assignMedia(m, '/in/anna.png', ['seg-1', 'seg-2']);
  assert.deepEqual([one.refused, by(one.movie, 'seg-2').inputs], [['seg-2'], undefined]);
  assert.deepEqual(assignMedia(m, '/in/anna.png', ['seg-2'], 'first').refused, []);
  const all = setEverywhere(m, '/in/anna.png', true);
  assert.deepEqual([all.skipped, by(all.movie, 'seg-2').inputs, by(all.movie, 'seg-3').inputs?.refs?.length], [[{ scene: 'seg-2', path: '/in/anna.png' }], undefined, 1]);
});

test('a film with an LTX scene is stitched natively with hard cuts; one LTX clip is the film; H3 films keep the Join clips recipe', async () => {
  const made = (m: MovieManifest) => m.items.filter(i => i.kind === 'segment').reduce((x, s) => completeItem(x, s.id, { outputId: `/out/${s.id}.mp4`, seconds: 5 }), m);
  const calls: unknown[] = [];
  const no = async (): Promise<never> => { calls.push('backend'); throw new Error('backend'); };
  const deps = { inspect: no, upload: no, preflight: no, epoch: no, run: no, wait: no, stitch: async (r: unknown) => { calls.push(r); return { path: '/out/film.mp4', seconds: 15 }; } } as unknown as AssembleDeps;
  const r = await assembleMovie(made(withLtx()), deps, () => true);
  assert.deepEqual([r.path, r.mismatch, r.fallback, calls], ['/out/film.mp4', false, undefined, [{ clips: ['/out/seg-1.mp4', '/out/seg-2.mp4', '/out/seg-3.mp4'], blends: [null, null] }]]);
  calls.length = 0;
  const single = made(setShotModel(addScene(newMovie('m', 'F'), 5), 'seg-1', ltx.name, 'ltx-2.5'));
  assert.equal((await assembleMovie(single, deps, () => true)).path, '/out/seg-1.mp4');
  assert.deepEqual(calls, []);
  const plain = assemblyPlan(made(three()));
  assert.ok(plain.ok && plain.mixed === undefined);
});

test('the planner knows which scenes are LTX: no seamless join beside them, an LTX scene text, and the proposal shows real cuts', () => {
  const m = { ...withLtx(), items: withLtx().items.map(i => i.id === 'brief' ? { ...i, text: 'story' } : i) }, limits = segmentLimits('minimax-h3')!;
  assert.match(outlineRequest(m, limits, 'write').user, /2\. 5s, .*LTX video model: never seamless/);
  const seg = (transition: string) => ({ title: 't', beat: 'b', seconds: 5, transition });
  const o = parseOutline(JSON.stringify({ lore: 'l', style: 's', cast: [], segments: ['cut', 'seamless', 'seamless'].map(seg) }), { ...m, wanted: { seconds: 15 } }, limits, 'suggest');
  assert.deepEqual(o.outline?.plan.segments.map(x => x.continuous), [false, false, false]);
  const ask = (id: string) => sceneRequest(existingSceneContext(m, id, 'none')!, 8192).system;
  assert.match(ask('seg-2'), /for the LTX video model[\s\S]*60 to 120 words/);
  assert.match(ask('seg-1'), /for the MiniMax H3 video model/);
  assert.doesNotMatch(ask('seg-1'), /60 to 120 words/);
  const plan = { lore: 'l', segments: [1, 2, 3].map(n => ({ title: `${n}`, prompt: 'p', seconds: 5, continuous: n > 1, dialogue: [] })) };
  const rows = planRows(m, plan).rows;
  assert.deepEqual(rows.map(r => [r.family, r.planned.continuous]), [[undefined, false], ['ltx-2.5', false], [undefined, false]]);
  // What the proposal says is what applying it does, and applying it twice changes nothing more.
  const once = applyPlan(m, plan);
  assert.deepEqual(applyPlan(once, plan), once);
});
