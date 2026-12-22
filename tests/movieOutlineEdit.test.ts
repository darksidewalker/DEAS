import test from 'node:test';
import assert from 'node:assert/strict';
import { addScene, newMovie, setBrief, type MovieManifest, type SegmentLimits } from '../src/lib/movieManifest.ts';
import { bibleText, composePlan, outlineSceneContext, parseBible, type Outline } from '../src/lib/moviePlanSteps.ts';
import { canBeSeamless, editOutlineCast, editOutlineScene, finishOutline, outlineFixed, outlineGaps, setOutlineTransition, snapSeconds } from '../src/lib/movieOutlineEdit.ts';

const limits: SegmentLimits = { min: 2, max: 15, step: 0.5 };
const movie = (): MovieManifest => setBrief(newMovie('m1', 'Chase', 30, '16:9'), { story: 'Anna chases Ben.' });
const seg = (title: string, prompt: string, seconds: number, continuous = false) => ({ title, prompt, seconds, continuous, dialogue: [] });
const outline = (): Outline => ({ plan: { lore: 'Night.', segments: [seg('Start', 'Anna sees Ben.', 5), seg('Alley', 'Ben hides.', 4), seg('Roof', 'Anna climbs.', 6)] }, cast: [{ name: 'Anna', look: 'red coat' }, { name: 'Ben', look: 'green hat' }], style: 'film' });

test('an edited beat, look and transition reach the scene requests and the finished plan', () => {
  let o = editOutlineScene(outline(), 1, { prompt: 'Ben hides in a tram.', seconds: 7 });
  o = setOutlineTransition(editOutlineCast(o, 0, { look: 'blue coat' }), 1, 'blend');
  o = finishOutline(o, movie(), limits, 'suggest');
  const third = outlineSceneContext(movie(), o, 2, [null, null, null]);
  assert.equal(third.previous?.beat, 'Ben hides in a tram.');
  assert.equal(third.previous?.transition, 'blend');
  assert.equal(third.cast[0].look, 'blue coat');
  const plan = composePlan(movie(), o, ['a', 'b', 'c'].map(prompt => ({ prompt, dialogue: [] })), limits, 'suggest').plan!;
  assert.deepEqual(plan.segments.map(s => [s.seconds, s.continuous, s.blend]), [[5, false, undefined], [7, false, 1], [6, false, undefined]]);
});

test('transitions: seamless and cut drop the blend, a blend keeps its length, the first scene has none', () => {
  const o = outline(); o.plan.segments[1].blend = 2;
  assert.equal(setOutlineTransition(o, 1, 'blend').plan.segments[1].blend, 2);
  const seamless = setOutlineTransition(o, 1, 'seamless').plan.segments[1];
  assert.deepEqual([seamless.continuous, seamless.blend], [true, undefined]);
  assert.equal(setOutlineTransition(o, 0, 'seamless').plan.segments[0].continuous, false);
});

test('finishing puts lengths on the grid, keeps the story text readable and drops empty cast entries', () => {
  assert.deepEqual([1, 5.2, 99].map(v => snapSeconds(v, limits)), [2, 5, 15]);
  const o = finishOutline({ ...outline(), style: ' warm\nfilm ', cast: [{ name: 'Anna: hero', look: 'red\ncoat' }, { name: ' ', look: 'x' }] }, movie(), limits, 'suggest');
  assert.deepEqual(parseBible(bibleText(o)), { lore: 'Night.', style: 'warm film', cast: [{ name: 'Anna hero', look: 'red coat' }] });
  assert.equal('style' in finishOutline({ ...outline(), style: ' ' }, movie(), limits, 'suggest'), false);
});

test('a scene without a title or text is named', () => {
  assert.deepEqual(outlineGaps(outline()), []);
  assert.deepEqual(outlineGaps(editOutlineScene(editOutlineScene(outline(), 0, { title: ' ' }), 2, { prompt: '' })), [1, 3]);
});

test('own, made and locked scenes keep length and transition; LTX scenes take no seamless join', () => {
  let m = addScene(addScene(movie(), 5), 5);
  const ids = m.items.filter(i => i.kind === 'segment').map(i => i.id);
  assert.equal(outlineFixed(m, 'suggest', 0), false);
  assert.equal(outlineFixed(m, 'write', 0), true);
  assert.equal(outlineFixed({ ...m, items: m.items.map(i => i.id === ids[0] ? { ...i, state: 'done' as const } : i) }, 'suggest', 0), true);
  assert.equal(outlineFixed({ ...m, items: m.items.map(i => i.id === ids[1] ? { ...i, locked: true } : i) }, 'suggest', 1), true);
  assert.deepEqual([canBeSeamless(m, 0), canBeSeamless(m, 1)], [false, true]);
  m = { ...m, items: m.items.map(i => i.id === ids[0] ? { ...i, family: 'ltx-2' as const, model: '/m/ltx.safetensors' } : i) };
  assert.equal(canBeSeamless(m, 1), false);
  const joined = finishOutline(setOutlineTransition(outline(), 1, 'seamless'), m, limits, 'suggest');
  assert.equal(joined.plan.segments[1].continuous, false);
});
