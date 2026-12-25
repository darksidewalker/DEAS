import test from 'node:test';
import assert from 'node:assert/strict';
import { addMedia, addScene, completeItem, newMovie, setBrief, type MovieItem, type MovieManifest, type SegmentLimits } from '../src/lib/movieManifest.ts';
import type { Outline } from '../src/lib/moviePlanSteps.ts';
import { checkRevision, outlineDiff, parseRevision, reviseRequest } from '../src/lib/movieOutlineRevise.ts';

const limits: SegmentLimits = { min: 2, max: 15, step: 0.5 };
const movie = (scenes = 0): MovieManifest => { let m = setBrief(newMovie('m1', 'Chase', 30, '16:9'), { story: 'Anna chases Ben.' }); for (let k = 0; k < scenes; k++) m = addScene(m, 5); return m; };
const seg = (title: string, prompt: string, continuous = false) => ({ title, prompt, seconds: 5, continuous, dialogue: [] });
const outline = (): Outline => ({ plan: { lore: 'Night.', segments: [seg('Start', 'Anna sees Ben.'), seg('Alley', 'Ben hides.', true), seg('Roof', 'Ben escapes.')] }, cast: [{ name: 'Anna', look: 'red coat' }, { name: 'Ben', look: 'green hat' }], style: 'film' });
const patch = (m: MovieManifest, id: string, x: Partial<MovieItem>): MovieManifest => ({ ...m, items: m.items.map(i => i.id === id ? { ...i, ...x } : i) });
const revise = (raw: object, m = movie(), o = outline(), mode: 'suggest' | 'write' = 'suggest') => checkRevision(raw, o, m, limits, mode);

test('the request holds the outline, the idea and the instruction, and never a file', () => {
  const m = addMedia(movie(), [{ path: '/in/secret.png', media: 'image', note: 'Anna' }]), o = outline();
  o.plan.segments[0] = { ...o.plan.segments[0], inputs: [{ media: '/in/secret.png', role: 'reference' }] } as never;
  const r = reviseRequest(m, o, limits, 'suggest', ' make the ending happier ');
  for (const text of ['Anna chases Ben.', '"beat":"Ben escapes."', '"transition":"seamless"', '"media":"m1"', 'm1. picture — Anna', 'Instruction: make the ending happier']) assert.ok(r.user.includes(text), text);
  assert.ok(!`${r.system}${r.user}`.includes('secret'));
  assert.equal(r.chars, r.system.length + r.user.length);
  const write = reviseRequest(movie(3), o, limits, 'write', 'x');
  assert.ok(write.system.includes('exactly these 3 scenes') && !write.system.includes('"seconds"?'));
});

test('what the answer leaves out stays word for word; only the changed scene differs', () => {
  const o = outline(), r = revise({ segments: [{ from: 1 }, { from: 2 }, { from: 3, beat: 'Ben gives up and they laugh.' }] }).revision!;
  assert.deepEqual(r.from, [0, 1, 2]);
  assert.deepEqual([r.outline.plan.segments[0], r.outline.plan.segments[1], r.outline.cast, r.outline.style, r.outline.plan.lore], [o.plan.segments[0], o.plan.segments[1], o.cast, 'film', 'Night.']);
  const d = outlineDiff(o, r);
  assert.deepEqual([d.same, d.rows.map(x => x.status), d.rows[2].before?.prompt, d.removed], [false, ['same', 'same', 'changed'], 'Ben escapes.', []]);
  assert.equal(outlineDiff(o, revise({ segments: [{ from: 1 }, { from: 2 }, { from: 3 }] }).revision!).same, true);
  assert.equal(outlineDiff(o, revise({ lore: 'Day.', style: ' ' }).revision!).lore, true);
});

test('scenes added, removed and moved are told apart; the film length asked for before does not refit them', () => {
  const o = outline(), m = { ...movie(), wanted: { seconds: 15, scenes: 3 } };
  const r = revise({ cast: [{ name: 'Anna', look: 'blue coat' }, { name: 'Zed', look: 'tall' }], segments: [{ from: 3 }, { from: null, title: 'Tram', beat: 'Anna rides.', seconds: 4.2, transition: 'blend' }, { from: 1 }] }, m).revision!;
  assert.deepEqual(r.from, [2, null, 0]);
  assert.deepEqual(r.outline.plan.segments.map(s => [s.title, s.seconds, s.blend]), [['Roof', 5, undefined], ['Tram', 4, 1], ['Start', 5, undefined]]);
  const d = outlineDiff(o, r);
  assert.deepEqual([d.rows.map(x => [x.status, x.moved]), d.removed, d.castRemoved, d.cast.map(c => [c.entry.name, c.before?.look])], [[['same', true], ['new', false], ['same', true]], [1], ['Ben'], [['Anna', 'red coat'], ['Zed', undefined]]]);
  // Only another number, because the scene before it went: not moved.
  assert.deepEqual(outlineDiff(o, revise({ segments: [{ from: 2 }, { from: 3 }] }).revision!).rows.map(x => x.moved), [false, false]);
});

test('a small model that forgets "from" is matched by title, then by place; one scene split in two keeps its first part', () => {
  assert.deepEqual(revise({ segments: [{ title: 'roof', beat: 'x' }, { title: 'Start', beat: 'y' }] }).revision!.from, [2, 0]);
  assert.deepEqual(revise({ segments: [{ title: 'A', beat: 'x' }, { title: 'B', beat: 'y' }, { title: 'C', beat: 'z' }] }).revision!.from, [0, 1, 2]);
  assert.deepEqual(revise({ segments: [{ from: 1 }, { from: '1', title: 'Again', beat: 'x', seconds: 5, transition: 'cut' }] }).revision!.from, [0, null]);
});

test('unusable answers are refused with the reason', () => {
  assert.match(revise({ segments: [{ from: 9 }] }).errors[0], /names no scene/);
  assert.match(revise({ segments: [] }).errors[0], /non-empty/);
  assert.match(revise({ segments: [{ from: 1 }, { from: null, title: 'New' }] }).errors.join(' '), /"prompt" must be text/);
  assert.match(parseRevision('I cannot.', outline(), movie(), limits, 'suggest').errors[0], /no JSON/);
  assert.match(revise({ segments: [{ from: 2 }, { from: 1 }, { from: 3 }] }, movie(3), outline(), 'write').errors[0], /exactly the 3 given scenes/);
});

test('made and locked scenes keep length and transition, a locked one stays and a made chain is not separated', () => {
  let m = completeItem(movie(3), 'seg-1', { outputId: '/out/1.mp4' });
  const longer = revise({ segments: [{ from: 1, seconds: 9 }, { from: 2, seconds: 9 }, { from: 3 }] }, m).revision!;
  assert.deepEqual(longer.outline.plan.segments.map(s => s.seconds), [5, 9, 5]);
  assert.match(revise({ segments: [{ from: 1 }, { from: 2 }] }, patch(m, 'seg-3', { locked: true })).errors[0], /Scene 3 is locked/);
  m = patch(completeItem(m, 'seg-2', { outputId: '/out/2.mp4' }), 'seg-2', { continuous: true });
  assert.match(revise({ segments: [{ from: 1 }, { from: 3 }, { from: 2 }] }, m).errors[0], /Scene 2 must stay directly after scene 1/);
  assert.ok(revise({ segments: [{ from: 3 }, { from: 1 }, { from: 2 }] }, m).revision);
});

test('media stay with their scene unless the answer places them; none are placed unasked', () => {
  const m = addMedia(movie(), [{ path: '/in/a.png', media: 'image' }, { path: '/in/b.png', media: 'image' }]), o = outline();
  o.plan.segments[1] = { ...o.plan.segments[1], inputs: [{ media: '/in/a.png', role: 'reference' }] } as never;
  const kept = revise({ segments: [{ from: 2 }, { from: 1, beat: 'x' }] }, m, o).revision!;
  assert.deepEqual([kept.outline.plan.segments.map(s => s.inputs), kept.warnings], [[[{ media: '/in/a.png', role: 'reference' }], undefined], []]);
  const placed = revise({ segments: [{ from: 1, inputs: [{ media: 'm2', role: 'first' }] }, { from: 2, inputs: [] }] }, m, o).revision!;
  assert.deepEqual(placed.outline.plan.segments.map(s => s.inputs), [[{ media: '/in/b.png', role: 'first' }], undefined]);
});
