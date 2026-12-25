import test from 'node:test';
import assert from 'node:assert/strict';
import { addScene, completeItem, failItem, newItem, newMovie, setMix, setMusicFile, setRemake, setTransition, type MovieManifest } from '../src/lib/movieManifest.ts';
import { previewMovieRun, type RunPreviewEnv } from '../src/lib/movieRunPreview.ts';

const env: RunPreviewEnv = { caps: { musicModel: true, canStitch: true }, musicSeconds: () => 16 };
const three = (): MovieManifest => [5, 4, 6].reduce((m, s) => addScene(m, s), newMovie('m1', 'F'));
const made = (m: MovieManifest, id: string) => completeItem(m, id, { outputId: `/out/${id}.mp4`, seconds: 5 });
const finished = () => completeItem(['seg-1', 'seg-2', 'seg-3'].reduce(made, three()), 'final', { outputId: '/out/film.mp4', seconds: 15 });
const withMusic = (m: MovieManifest): MovieManifest => ({ ...m, items: [...m.items, { ...newItem('music', 'music', 'Music', ['brief'], 'warm piano'), enabled: true as const }] });
const r3 = (n: number) => Math.round(n * 1000) / 1000;

test('an unmade movie lists chain, scene, film, music and mix with their real lengths and leaves the movie alone', () => {
  const m = withMusic(setTransition(three(), 'seg-2', 'seamless')), before = JSON.stringify(m);
  const p = previewMovieRun(m, env);
  // 5 s → 124 frames, + 4 s continued → 6 × 17 = 102 frames; 6 s → 158 frames (17k+5).
  assert.deepEqual(p, { end: { kind: 'done' }, steps: [
    { kind: 'scene', ids: ['seg-1', 'seg-2'], seconds: r3(226 / 24), again: 0 },
    { kind: 'scene', ids: ['seg-3'], seconds: r3(158 / 24), again: 0 },
    { kind: 'film', clips: 3, seconds: 16 },
    { kind: 'music', seconds: 16 },
    { kind: 'mix', seconds: 16 },
  ] });
  assert.equal(JSON.stringify(m), before);
});

test('only what is left is listed: a remake brings the film back, a blend shortens it, a finished movie has no steps', () => {
  assert.deepEqual(previewMovieRun(finished(), env), { steps: [], end: { kind: 'done' } });
  const p = previewMovieRun(setRemake(finished(), 'seg-3', true), env);
  assert.deepEqual(p.steps, [{ kind: 'scene', ids: ['seg-3'], seconds: r3(158 / 24), again: 0 }, { kind: 'film', clips: 3, seconds: r3(10 + 158 / 24) }]);
  assert.deepEqual(previewMovieRun(setTransition(finished(), 'seg-2', 'blend', 1), env).steps, [{ kind: 'film', clips: 3, seconds: 14 }]);
});

test('a chain with one missing scene says how many finished scenes are made again with it', () => {
  const m = made(setTransition(three(), 'seg-2', 'seamless'), 'seg-1');
  assert.deepEqual(previewMovieRun(m, env).steps[0], { kind: 'scene', ids: ['seg-1', 'seg-2'], seconds: r3(226 / 24), again: 1 });
});

test('a chosen track is mixed, not made; the H3 audio-reference mode mixes nothing and makes the scenes with it', () => {
  const m = setMusicFile(finished(), '/in/track.flac');
  assert.deepEqual(previewMovieRun(m, env).steps, [{ kind: 'mix', seconds: 15 }]);
  const steps = previewMovieRun(setMix(m, { mode: 'h3-reference' }), env).steps;
  assert.deepEqual(steps.map(s => s.kind), ['scene', 'scene', 'scene', 'film']);
});

test('where the run would stop is said up front: failed scene, no stitching, no music model, a refused hand-over', () => {
  assert.deepEqual(previewMovieRun(failItem(three(), 'seg-2'), env), { steps: [], end: { kind: 'blocked', why: 'failed', id: 'seg-2' } });
  assert.deepEqual(previewMovieRun(newMovie('x', 'x'), env).end, { kind: 'blocked', why: 'noScenes' });
  const noStitch = previewMovieRun(three(), { ...env, caps: { musicModel: true, canStitch: false } });
  assert.deepEqual([noStitch.steps.length, noStitch.end], [3, { kind: 'blocked', why: 'noFilmRecipe' }]);
  const noMusic = previewMovieRun(withMusic(three()), { ...env, caps: { musicModel: false, canStitch: true } });
  assert.deepEqual([noMusic.steps.length, noMusic.end], [4, { kind: 'blocked', why: 'noMusicModel' }]);
  const refused = previewMovieRun(three(), { ...env, refusal: s => s.kind === 'scene' && s.id === 'seg-2' ? { key: 'k', detail: 'd' } : undefined });
  assert.deepEqual([refused.steps.length, refused.end], [1, { kind: 'refused', ids: ['seg-2'], key: 'k', detail: 'd' }]);
});
