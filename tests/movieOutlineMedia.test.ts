import test from 'node:test';
import assert from 'node:assert/strict';
import { addMedia, moveMedia, newMovie, removeMedia, scenesUsing, setBrief, type MovieManifest } from '../src/lib/movieManifest.ts';
import { composePlan, parseOutline, type WrittenScene } from '../src/lib/moviePlanSteps.ts';
import { applyPlan, segmentLimits } from '../src/lib/movieStory.ts';

const limits = segmentLimits('minimax-h3')!;
const movie = (): MovieManifest => addMedia(setBrief(newMovie('m', 'Film'), { story: 'Anna walks to the castle.' }), [
  { path: '/in/anna.png', media: 'image' }, { path: '/in/castle.png', media: 'image' }, { path: '/in/dragon.png', media: 'image' },
]);
const answer = JSON.stringify({ lore: 'A tale.', style: 'Film', cast: [], segments: ['anna', 'castle', 'dragon'].map((x, n) => ({ title: x, beat: `The ${x}.`, seconds: 5, transition: 'cut', inputs: [{ media: `m${n + 1}`, role: 'reference' }] })) });
const written: WrittenScene[] = ['Anna.', 'Castle.', 'Dragon.'].map(prompt => ({ prompt, dialogue: [] }));
const planned = () => { const m = movie(), o = parseOutline(answer, m, limits, 'suggest').outline!; return { m, o }; };
/** The scenes each file ends up in when the outline is written out and applied to the movie as it is now. */
const lands = (m: MovieManifest, o: ReturnType<typeof planned>['o']) => {
  const c = composePlan(m, o, written, limits, 'suggest');
  assert.deepEqual(c.errors, []);
  const done = applyPlan(m, c.plan!, { replan: true });
  return { used: Object.fromEntries((m.media ?? []).map(x => [x.path, scenesUsing(done, x.path)])), warnings: c.warnings };
};

test('media keep their scenes when the pool is reordered while an outline exists', () => {
  const { m, o } = planned();
  assert.deepEqual(lands(moveMedia(m, '/in/dragon.png', 0), o).used, { '/in/anna.png': ['seg-1'], '/in/castle.png': ['seg-2'], '/in/dragon.png': ['seg-3'] });
});
test('a removed medium is named and no other one takes its scene', () => {
  const { m, o } = planned();
  const r = lands(removeMedia(m, '/in/anna.png'), o);
  assert.deepEqual(r.used, { '/in/castle.png': ['seg-2'], '/in/dragon.png': ['seg-3'] });
  assert.ok(r.warnings.some(w => w.includes('anna.png') && w.includes('scene 1')), r.warnings.join('\n'));
});
