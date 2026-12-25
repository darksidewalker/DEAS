import test from 'node:test';
import assert from 'node:assert/strict';
import { addMedia, addScene, completeItem, manifestProblem, newMovie, setBrief, type MovieItem, type MovieManifest, type SegmentLimits } from '../src/lib/movieManifest.ts';
import { applyPlan, planDiff, planRows } from '../src/lib/movieStory.ts';
import { bibleText, checkOutline, composePlan, outlineSceneContext, parseBible, type Outline } from '../src/lib/moviePlanSteps.ts';
import { addOutlineScene, canBeSeamless, editOutlineCast, editOutlineScene, finishOutline, followOrder, followOutlineWarnings, moveOutlineScene, orderProblem, outlineAddBlock, outlineFixed, outlineGaps, outlineMoveBlock, outlineRemoveBlock, removeOutlineScene, sceneLosses, setOutlineTransition, snapSeconds, withMovieTimes } from '../src/lib/movieOutlineEdit.ts';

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

const planned = (): Outline => ({ plan: { lore: 'Night.', segments: [
  seg('A', 'a', 5), { ...seg('B', 'b', 4, true), inputs: [{ media: '/in/anna.png', role: 'reference' as const }] }, { ...seg('C', 'c', 6), blend: 1 }, seg('D', 'd', 3, true),
] }, cast: [], style: 'film' });
const titles = (o: Outline) => o.plan.segments.map(s => s.title).join('');
const withScenes = (count: number): MovieManifest => { let m = movie(); for (let k = 0; k < count; k++) m = addScene(m, 5); return m; };
const patchScene = (m: MovieManifest, n: number, patch: Partial<MovieItem>): MovieManifest => { const id = m.items.filter(i => i.kind === 'segment')[n].id; return { ...m, items: m.items.map(i => i.id === id ? { ...i, ...patch } : i) }; };

test('moving a scene takes everything it carries and fixes the transition of the opening scene', () => {
  const up = moveOutlineScene(planned(), movie(), 'suggest', 1, 0)!;
  assert.equal(titles(up.outline), 'BACD');
  assert.deepEqual([up.from, up.opened, up.cut, up.orphaned], [[1, 0, 2, 3], true, [], []]);
  assert.deepEqual(up.outline.plan.segments.map(s => [s.continuous, s.blend]), [[false, undefined], [false, undefined], [false, 1], [true, undefined]]);
  assert.deepEqual(up.outline.plan.segments[0].inputs, [{ media: '/in/anna.png', role: 'reference' }]);
  const down = moveOutlineScene(planned(), movie(), 'suggest', 2, 3)!;
  assert.deepEqual([titles(down.outline), down.opened], ['ABDC', false]);
  assert.equal(down.outline.plan.segments[2].continuous, true);
  assert.equal(outlineMoveBlock(planned(), movie(), 'suggest', 0, -1)?.why, 'edge');
  assert.equal(moveOutlineScene(planned(), movie(), 'suggest', 3, 4), undefined);
});

test('a seamless scene moved next to an LTX scene becomes a cut and is named; the LTX scene moves with its outline scene', () => {
  const m = patchScene(withScenes(1), 0, { family: 'ltx-2', model: 'ltx.safetensors' });
  const change = moveOutlineScene(planned(), m, 'suggest', 3, 2)!;
  assert.deepEqual([change.cut, change.outline.plan.segments.map(s => s.continuous)], [[2], [false, false, true, false]]);
  // Scene 1 moves behind scene 2: what follows it is next to an LTX scene now, the new first scene is not.
  const down = moveOutlineScene(change.outline, m, 'suggest', 0, 1)!;
  assert.deepEqual([titles(down.outline), down.cut, down.outline.plan.segments[2].continuous], ['BADC', [3], false]);
});

test('added and removed scenes: an empty cut, never none, at most 60, media that lose their scene are named', () => {
  const m = addMedia(movie(), [{ path: '/in/anna.png', media: 'image' }]);
  const added = addOutlineScene(planned(), m, 'suggest', 2, 5)!;
  assert.deepEqual(added.from, [0, 1, null, 2, 3]);
  assert.deepEqual(added.outline.plan.segments[2], { title: '', prompt: '', seconds: 5, continuous: false, dialogue: [] });
  assert.deepEqual(outlineGaps(added.outline), [3]);
  const first = addOutlineScene(planned(), m, 'suggest', 0, 5)!.outline;
  assert.equal(first.plan.segments[0].title, '');
  const removed = removeOutlineScene(planned(), m, 'suggest', 1)!;
  assert.deepEqual([titles(removed.outline), removed.orphaned], ['ACD', ['/in/anna.png']]);
  // Kept in every scene: nothing to report.
  assert.deepEqual(removeOutlineScene(planned(), { ...m, media: [{ path: '/in/anna.png', media: 'image', everywhere: true }] }, 'suggest', 1)!.orphaned, []);
  // Removing the opening scene makes the next one the opening.
  const opening = removeOutlineScene(planned(), m, 'suggest', 0)!;
  assert.deepEqual([opening.opened, opening.outline.plan.segments[0].continuous], [true, false]);
  const one: Outline = { ...planned(), plan: { lore: '', segments: [seg('A', 'a', 5)] } };
  assert.deepEqual(outlineRemoveBlock(one, m, 'suggest', 0), { why: 'only' });
  assert.equal(removeOutlineScene(one, m, 'suggest', 0), undefined);
  const full: Outline = { ...planned(), plan: { lore: '', segments: Array.from({ length: 60 }, () => seg('A', 'a', 2)) } };
  assert.deepEqual(outlineAddBlock(full, m, 'suggest', 3), { why: 'max' });
  assert.equal(addOutlineScene(full, m, 'suggest', 3, 5), undefined);
});

test('writing your own scenes allows no change of their number or order', () => {
  for (const block of [outlineAddBlock(planned(), withScenes(4), 'write', 4), outlineRemoveBlock(planned(), withScenes(4), 'write', 3), outlineMoveBlock(planned(), withScenes(4), 'write', 0, 1)]) assert.deepEqual(block, { why: 'write' });
  assert.equal(moveOutlineScene(planned(), withScenes(4), 'write', 0, 1), undefined);
});

test('scenes with something of their own move and go with their outline scene; what a removal takes is known', () => {
  const four = withScenes(4), at = (patch: Partial<MovieItem>) => patchScene(four, 2, patch);
  assert.deepEqual(sceneLosses(four, 2), []);
  assert.deepEqual(sceneLosses(four, 2, true), ['text']);
  assert.deepEqual(sceneLosses(four, 9), []);
  assert.deepEqual(sceneLosses(at({ inputs: { first: { path: '/in/a.png', media: 'image' } }, sampling: { steps: 20 } }), 2), ['inputs', 'settings']);
  const made = completeItem(four, 'seg-3', { outputId: '/out/3.mp4' });
  assert.deepEqual(sceneLosses(made, 2, true), ['text', 'clip']);
  for (const n of [0, 1, 2, 3]) assert.equal(outlineRemoveBlock(planned(), made, 'suggest', n), undefined);
  assert.equal(outlineAddBlock(planned(), made, 'suggest', 2), undefined);
  assert.equal(outlineMoveBlock(planned(), made, 'suggest', 1, 2), undefined);
  // A locked scene moves, but stays in the movie.
  assert.deepEqual(outlineRemoveBlock(planned(), at({ locked: true }), 'suggest', 2), { why: 'locked', n: 3 });
  assert.equal(outlineMoveBlock(planned(), at({ locked: true }), 'suggest', 2, 3), undefined);
});

test('a made seamless chain moves as a whole, and nothing comes between its scenes', () => {
  let m = withScenes(4);
  m = patchScene(completeItem(completeItem(m, 'seg-2', { outputId: '/out/2.mp4' }), 'seg-3', { outputId: '/out/3.mp4' }), 2, { continuous: true });
  assert.deepEqual(outlineAddBlock(planned(), m, 'suggest', 2), { why: 'chain', n: 3 });
  assert.deepEqual(outlineRemoveBlock(planned(), m, 'suggest', 1), { why: 'chain', n: 3 });
  assert.equal(outlineRemoveBlock(planned(), m, 'suggest', 2), undefined); // its last scene can go
  assert.deepEqual(moveOutlineScene(planned(), m, 'suggest', 2, 1)!.from, [1, 2, 0, 3]);
  assert.deepEqual(moveOutlineScene(planned(), m, 'suggest', 0, 1)!.from, [1, 2, 0, 3]);
  assert.deepEqual(moveOutlineScene(planned(), m, 'suggest', 1, 2)!.from, [0, 3, 1, 2]);
  assert.deepEqual([orderProblem(m, 4, [1, 2, 0, 3]), orderProblem(m, 4, [1, 0, 2, 3]), orderProblem(m, 4, [0, 1, null, 2]), orderProblem(m, 4, [0, 1, 3])], [undefined, { why: 'chain', n: 3 }, { why: 'chain', n: 3 }, undefined]);
  // The made scene behind the outline's last one continues it: that one stays last.
  const three: Outline = { ...planned(), plan: { lore: '', segments: planned().plan.segments.slice(0, 2) } };
  assert.deepEqual([outlineAddBlock(three, m, 'suggest', 2), outlineRemoveBlock(three, m, 'suggest', 1), outlineMoveBlock(three, m, 'suggest', 0, 1), outlineMoveBlock(three, m, 'suggest', 1, 0)], Array(4).fill({ why: 'chain', n: 3 }));
  assert.deepEqual(orderProblem(m, 2, [1, 0]), { why: 'chain', n: 3 });
});

test('applying the plan arranges the movie: clips follow their scene, a removed one leaves, a new one comes in between', () => {
  let m = withScenes(4);
  m = completeItem(completeItem(m, 'seg-1', { outputId: '/out/1.mp4' }), 'seg-4', { outputId: '/out/4.mp4' });
  let o = outline(); o.plan.segments.push(seg('End', 'They meet.', 5));
  const steps = [moveOutlineScene(o, m, 'suggest', 3, 2)!];
  let order = followOrder(undefined, m, 4, steps[0].from);
  steps.push(removeOutlineScene(steps[0].outline, m, 'suggest', 1)!); order = followOrder(order, m, 4, steps[1].from);
  steps.push(addOutlineScene(steps[1].outline, m, 'suggest', 1, 5)!); order = followOrder(order, m, 3, steps[2].from);
  assert.deepEqual(order, { lands: ['seg-1', null, 'seg-4', 'seg-3'], dropped: ['seg-2'] });
  o = editOutlineScene(steps[2].outline, 1, { title: 'Tram', prompt: 'Ben takes a tram.' });
  const opts = { replan: true, order }, next = applyPlan(m, o.plan, opts), scenes = next.items.filter(i => i.kind === 'segment');
  assert.deepEqual(scenes.map(i => [i.id, i.title, i.state]), [['seg-1', '', 'done'], ['seg-5', 'Tram', 'planned'], ['seg-4', '', 'done'], ['seg-3', 'Roof', 'planned']]);
  assert.equal(scenes[2].revisions.find(r => r.n === scenes[2].revision)?.result?.outputId, '/out/4.mp4');
  assert.deepEqual(next.items.find(i => i.id === 'final')!.deps, scenes.map(i => i.id));
  assert.equal(manifestProblem(next), undefined);
  const { rows, removed } = planRows(m, o.plan, opts), d = planDiff(m, o.plan, opts);
  assert.deepEqual([rows.map(r => r.status), removed.map(x => x.id)], [['kept', 'new', 'kept', 'changed'], ['seg-2']]);
  assert.deepEqual([d.added, d.lockedKept, d.removed], [1, ['seg-1', 'seg-4'], ['seg-2']]);
});

test('Plan from my scenes takes the lengths and transitions the scenes have now; a suggested outline keeps its own', () => {
  const m = patchScene(patchScene(withScenes(4), 1, { seconds: 8 }), 2, { blend: 0.5 });
  const mine = withMovieTimes(planned(), m, 'write');
  assert.deepEqual(mine.plan.segments.map(s => [s.seconds, s.continuous, s.blend]), [[5, false, undefined], [8, false, undefined], [5, false, 0.5], [5, false, undefined]]);
  assert.equal(withMovieTimes(mine, m, 'write'), mine);
  const own = planned();
  assert.equal(withMovieTimes(own, m, 'suggest'), own);
});

test('media kept in every scene are nothing of its own, and the movie scene of a removed one does not stay behind', () => {
  const ref = { path: '/in/anna.png', media: 'image' as const, mediaMode: 'video' as const, second: 0, strength: 1 };
  let m: MovieManifest = { ...withScenes(4), media: [{ path: ref.path, media: 'image', everywhere: true }] };
  for (let n = 0; n < 4; n++) m = patchScene(m, n, { inputs: { refs: [ref] } });
  assert.deepEqual(sceneLosses(m, 1), []);
  const change = removeOutlineScene(planned(), m, 'suggest', 1)!;
  const left = applyPlan(m, change.outline.plan, { replan: true, order: followOrder(undefined, m, 4, change.from) }).items.filter(i => i.kind === 'segment');
  assert.deepEqual(left.map(i => i.id), ['seg-1', 'seg-3', 'seg-4']);
});

test('an added and moved outline is what the scene requests and the finished plan are built from', () => {
  let o = addOutlineScene(outline(), movie(), 'suggest', 3, 5)!.outline;
  o = editOutlineScene(o, 3, { title: 'Tram', prompt: 'Ben takes a tram.' });
  o = moveOutlineScene(o, movie(), 'suggest', 3, 2)!.outline;
  o = removeOutlineScene(o, movie(), 'suggest', 1)!.outline;
  o = finishOutline(o, movie(), limits, 'suggest');
  const last = outlineSceneContext(movie(), o, 2, [null, null, null]);
  assert.deepEqual([last.total, last.scene.title, last.previous?.title], [3, 'Roof', 'Tram']);
  const plan = composePlan(movie(), o, ['a', 'b', 'c'].map(prompt => ({ prompt, dialogue: [] })), limits, 'suggest').plan!;
  assert.deepEqual(plan.segments.map(s => [s.title, s.seconds]), [['Start', 5], ['Tram', 5], ['Roof', 6]]);
  assert.equal(applyPlan(movie(), plan).items.filter(i => i.kind === 'segment').length, 3);
});

test('outline warnings follow their scenes and never keep a wrong scene number, count or total', () => {
  // Real warnings from the outline check, so a reworded message fails here.
  let m = addMedia(movie(), [{ path: '/in/run.mp4', media: 'video' }, { path: '/in/anna.png', media: 'image' }]);
  m = addScene(addScene(addScene(addScene(m, 5), 5), 5), 5);
  // Four scenes with inputs of their own for three planned ones.
  m = { ...m, items: m.items.map(i => i.kind === 'segment' ? { ...i, inputs: { first: { path: '/in/own.png', media: 'image' as const } } } : i), wanted: { seconds: 18, scenes: 3 } };
  const beat = (title: string, extra: object = {}) => ({ title, beat: `${title} happens`, seconds: 5, transition: 'cut', ...extra });
  const check = checkOutline({ lore: 'Night.', cast: 'nobody', segments: [beat('A'), beat('B', { inputs: [{ media: 'm1', role: 'first' }], dialogue: [{ speaker: 'Zed', line: 'Hi' }] }), beat('C')] }, m, limits, 'suggest');
  const o = check.outline!, all = check.warnings;
  const at = (n: number) => [`Segment ${n}: Zed speaks but the prompt does not name them.`, `Segment ${n}: run.mp4 is not a picture, so it is used as a reference instead of a frame.`];
  const unplaced = all.find(w => w.startsWith('The plan did not say where anna.png'))!, kept = all.find(w => w.startsWith('The plan has 3 scenes but'))!;
  const lengths = 'Scene lengths adjusted to 18 s in total (the planner gave 15 s).', cast = '"cast" is not a list; the outline has no cast sheet.';
  assert.deepEqual(all, [...at(2), unplaced, kept, cast, lengths]);
  // Nothing changed, or only a text: everything stays.
  assert.deepEqual(followOutlineWarnings(all, o, editOutlineScene(o, 0, { prompt: 'x' })), all);
  const moved = moveOutlineScene(o, movie(), 'suggest', 1, 0)!;
  assert.deepEqual(followOutlineWarnings(all, o, moved.outline, moved.from), [...at(1), unplaced, kept, cast, lengths]);
  const added = addOutlineScene(o, movie(), 'suggest', 1, 5)!;
  assert.deepEqual(followOutlineWarnings(all, o, added.outline, added.from), [...at(3), cast]);
  const removed = removeOutlineScene(o, movie(), 'suggest', 0)!;
  assert.deepEqual(followOutlineWarnings(all, o, removed.outline, removed.from), [...at(1), unplaced, cast]);
  const gone = removeOutlineScene(o, movie(), 'suggest', 1)!;
  assert.deepEqual(followOutlineWarnings(all, o, gone.outline, gone.from), [unplaced, cast]);
  // A length typed into the outline changes the total as well.
  assert.deepEqual(followOutlineWarnings(all, o, editOutlineScene(o, 0, { seconds: 9 })), all.filter(w => w !== lengths));
});

test('a total that cannot be reached and media without room are dropped when they stop holding', () => {
  const pictures = Array.from({ length: 10 }, (_, n) => ({ path: `/in/${n}.png`, media: 'image' as const }));
  const m = { ...addMedia(movie(), pictures), wanted: { seconds: 29.9 } };
  const check = checkOutline({ lore: 'Night.', segments: [{ title: 'A', beat: 'a', seconds: 15, transition: 'cut' }, { title: 'B', beat: 'b', seconds: 15, transition: 'cut' }] }, m, limits, 'suggest');
  const total = check.warnings.find(w => w.startsWith('The scenes make 30 s'))!, full = check.warnings.find(w => w.startsWith('Not placed in any scene'))!;
  assert.ok(total && full, check.warnings.join(' | '));
  const added = addOutlineScene(check.outline!, m, 'suggest', 2, 5)!;
  const left = followOutlineWarnings(check.warnings, check.outline!, added.outline, added.from);
  assert.ok(!left.includes(total) && !left.includes(full), left.join(' | '));
});
