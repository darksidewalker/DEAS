import test from 'node:test';
import assert from 'node:assert/strict';
import { newMovie, setBrief, type MovieManifest, type SegmentLimits } from '../src/lib/movieManifest.ts';
import { outlineSceneContext, sceneRequest, type Outline, type WrittenScene } from '../src/lib/moviePlanSteps.ts';
import { editOutlineCast, editOutlineScene, finishOutline, setOutlineTransition } from '../src/lib/movieOutlineEdit.ts';
import { sceneBasis, staleScenes, type SceneBasis } from '../src/lib/movieOutlineRewrite.ts';

const limits: SegmentLimits = { min: 2, max: 15, step: 0.5 };
const movie = (): MovieManifest => setBrief(newMovie('m1', 'Chase', 30, '16:9'), { story: 'Anna chases Ben.' });
const outline = (count = 6): Outline => ({ plan: { lore: 'Night.', segments: Array.from({ length: count }, (_, n) => ({ title: `T${n + 1}`, prompt: `Beat ${n + 1}.`, seconds: 5, continuous: false, dialogue: [] })) }, cast: [{ name: 'Anna', look: 'red coat' }], style: 'film' });
const texts = (count: number, upTo = count): (WrittenScene | null)[] => Array.from({ length: count }, (_, n) => n < upTo ? { prompt: `Text ${n + 1}.`, exit: `Exit ${n + 1}.`, dialogue: [] } : null);
/** Writes scenes 1..upTo in order, as the writing loop does: each from the ones before it. */
function written(o: Outline, upTo: number, context = 8192, m = movie()) {
  const all = texts(o.plan.segments.length, upTo);
  const basis = all.map((w, n) => w ? sceneBasis(outlineSceneContext(m, o, n, all.map((x, k) => k < n ? x : null)), context) : null);
  return { all, basis };
}
/** The stale scenes (1-based) with why, after `change`. */
const stale = (before: { all: (WrittenScene | null)[]; basis: (SceneBasis | null)[] }, o: Outline, follow = false, m = movie()) =>
  Object.fromEntries([...staleScenes(before.all, before.basis, n => outlineSceneContext(m, o, n, before.all), follow)].map(([n, why]) => [n + 1, why]));

test('nothing is stale without a change, also when written texts came in later or fields only differ in spaces', () => {
  const o = outline(), before = written(o, 4);
  assert.deepEqual(stale(before, o, true), {});
  assert.deepEqual(stale(before, finishOutline(editOutlineScene(o, 1, { title: ' T2 ', prompt: 'Beat 2.  ' }), movie(), limits, 'suggest'), true), {});
});

test('a length is in its own request only; the scene written from that text follows it', () => {
  const o = outline(), before = written(o, 4), edited = editOutlineScene(o, 1, { seconds: 7 });
  assert.deepEqual(stale(before, edited), { 2: 'own' });
  assert.deepEqual(stale(before, edited, true), { 2: 'own', 3: 'previous', 4: 'previous' });
  // Unwritten scenes are never listed, and their edits reach only requests that hold them.
  assert.deepEqual(stale(before, editOutlineScene(o, 5, { seconds: 7 }), true), {});
});

test('a beat reaches the scene before, the two before that, itself and every story so far', () => {
  const o = outline(), before = written(o, 6);
  assert.deepEqual(stale(before, editOutlineScene(o, 3, { prompt: 'New.' })), { 1: 'neighbour', 2: 'neighbour', 3: 'neighbour', 4: 'own', 5: 'neighbour', 6: 'neighbour' });
  // Scene 6 alone: the next beat of scene 5 and the later beats of 3 and 4; scenes 1 and 2 never see it.
  assert.deepEqual(stale(before, editOutlineScene(o, 5, { prompt: 'New.' })), { 3: 'neighbour', 4: 'neighbour', 5: 'neighbour', 6: 'own' });
});

test('a transition is in the request before it, its own and the ones after it, not in the later beats', () => {
  const o = outline(), before = written(o, 6);
  assert.deepEqual(stale(before, setOutlineTransition(o, 3, 'blend')), { 3: 'neighbour', 4: 'own', 5: 'neighbour', 6: 'neighbour' });
  assert.deepEqual(stale(written(o, 3), setOutlineTransition(o, 3, 'blend')), { 3: 'neighbour' });
});

test('story bible, style, cast, title and aspect make every written scene stale', () => {
  const o = outline(), before = written(o, 3), all = { 1: 'film', 2: 'film', 3: 'film' };
  assert.deepEqual(stale(before, { ...o, plan: { ...o.plan, lore: 'Day.' } }), all);
  assert.deepEqual(stale(before, { ...o, style: 'noir' }), all);
  assert.deepEqual(stale(before, editOutlineCast(o, 0, { look: 'blue coat' })), all);
  assert.deepEqual(stale(before, o, false, { ...movie(), aspect: '9:16' }), all);
});

test('what the context window left out of a request does not make its scene stale', () => {
  const o = outline(30);
  o.plan.segments.forEach(s => { s.prompt = `${s.prompt} ${'x'.repeat(600)}`; });
  const before = written(o, 30, 4096);
  const request = sceneRequest(outlineSceneContext(movie(), o, 29, before.all), 4096).user;
  assert.ok(request.includes('"T1"') && !request.includes('"T5"'), 'the fixture must drop old story');
  const edited = editOutlineScene(o, 4, { title: 'Renamed' });
  assert.equal(stale(before, edited)[30], undefined);
  assert.equal(stale(before, edited)[6], 'neighbour');
  // The window a scene was written with is the one compared.
  assert.equal(before.basis[29]!.context, 4096);
});

test('replaced previous text makes the next scene stale; a scene written without one is left alone', () => {
  const o = outline(), before = written(o, 3);
  const rewritten = before.all.map((w, n) => n === 0 ? { ...w!, prompt: 'Another take.' } : w);
  assert.deepEqual(stale({ all: rewritten, basis: before.basis }, o), { 2: 'previous' });
  // Scene 1 had failed when scene 2 was written; retrying it does not write scene 2 again.
  const gap = [null, before.all[1], before.all[2]];
  const basis = [null, sceneBasis(outlineSceneContext(movie(), o, 1, [null]), 8192), before.basis[2]];
  assert.deepEqual(stale({ all: [before.all[0], gap[1], gap[2]], basis }, o, true), {});
  // The next scene's written text is not part of what a scene follows from.
  assert.deepEqual(stale({ all: before.all.map((w, n) => n === 2 ? { ...w!, entry: 'New start.' } : w), basis: before.basis }, o), {});
});

test('changed media, inputs or video model of a scene are named as such', () => {
  const o = outline(), before = written(o, 3);
  const found = staleScenes(before.all, before.basis, n => outlineSceneContext(movie(), o, n, before.all, k => k === 2 ? 'first frame: a picture' : undefined), false);
  assert.deepEqual([...found], [[2, 'media']]);
  assert.deepEqual(stale(before, o, false, { ...movie(), render: { source: 'movie', model: 'ltx.safetensors', family: 'ltx-2' } }), { 1: 'media', 2: 'media', 3: 'media' });
});
