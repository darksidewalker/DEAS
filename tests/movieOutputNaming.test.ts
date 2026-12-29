import test from 'node:test';
import assert from 'node:assert/strict';
import { newMovie, setBrief, parseManifest, validMovieName } from '../src/lib/movieManifest.ts';
import { applyPlan } from '../src/lib/movieStory.ts';
import { chainHandoff, chainOf } from '../src/lib/movieChainRun.ts';
import { shotHandoff } from '../src/lib/movieSegments.ts';
import { movieOutput, namingOptions } from '../src/lib/outputNaming.ts';

const model = { name: 'h3.safetensors', path: '/m/h3' };
const src = (p: string) => p;
const film = applyPlan(setBrief(newMovie('movie-ab12cd34', 'F', 10, '16:9'), { story: 's' }), {
  lore: 'l', segments: ['31A Road', 'Moon'].map((title, i) => ({ title, prompt: title, seconds: 5, continuous: !!i, dialogue: [] })),
});

test('Movie Maker passes scene names in take order and preserves the Studio directory', () => {
  const m = parseManifest(JSON.stringify({ ...film, filePattern: 'scene_%scene%_%seed%',
    items: film.items.map(s => s.id === 'seg-2' ? { ...s, fileStem: 'moon_%take%' } : s) }));
  const c = chainOf(m, 'seg-1')!;
  const chain = chainHandoff(m, c.chain, c.index, model, true, src);
  assert.ok('handoff' in chain);
  assert.deepEqual(chain.handoff.movieNames, ['scene_31A_%seed%', 'moon_02']);
  const shot = shotHandoff(m, 'seg-1', model, false, src);
  assert.ok('handoff' in shot);
  assert.equal(movieOutput('raw/video/day/default', shot.handoff.movieNames?.[0], 123), 'raw/video/day/scene_31A_123');
});

test('legacy movies and disabled options keep default naming, unsafe patterns fail closed', () => {
  const shot = shotHandoff(film, 'seg-1', model, true, src);
  assert.ok('handoff' in shot && !('movieNames' in shot.handoff));
  assert.equal(movieOutput('raw/video/default', undefined, 0), 'raw/video/default');
  assert.deepEqual(namingOptions({ latent: false }), {});
  assert.deepEqual(namingOptions({ rtx: true, model: true }), { nameStages: ['model', 'rtx'] });
  for (const bad of ['../away', 'NUL', 'C:/x', '%unknown%', 'x'.repeat(81)]) {
    assert.equal(validMovieName(bad), false);
    assert.throws(() => parseManifest(JSON.stringify({ ...film, filePattern: bad })));
  }
});
