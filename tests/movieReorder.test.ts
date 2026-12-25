import test from 'node:test';
import assert from 'node:assert/strict';
import { addMedia, addScene, completeItem, manifestProblem, moveMedia, moveScene, newItem, newMovie, sceneGroup, setBrief, setMix, setMusicFile, setTransition, type MovieManifest } from '../src/lib/movieManifest.ts';
import { assemblyPlan } from '../src/lib/movieAssemble.ts';

const ids = (m: MovieManifest) => m.items.filter(i => i.kind === 'segment').map(i => i.id);
/** Four scenes: seg-1 | seg-2 ⟿ seg-3 (a seamless chain) | seg-4, all made, the film joined. */
const made = (): MovieManifest => {
  let m = setBrief(newMovie('mv', 'Order'), { story: 's' });
  for (const s of [5, 4, 3, 6]) m = addScene(m, s);
  m = setTransition(m, 'seg-3', 'seamless');
  for (const id of ids(m)) m = completeItem(m, id, { outputId: `/out/${id}.mp4`, seconds: m.items.find(i => i.id === id)!.seconds });
  return completeItem(m, 'final', { outputId: '/out/film.mp4' });
};

test('media take a new place in the pool; nothing goes stale and other fields stay', () => {
  let m = addMedia(newMovie('mv', 'x'), [{ path: '/a.png', media: 'image', note: 'Anna' }, { path: '/b.png', media: 'image' }, { path: '/c.wav', media: 'audio' }]);
  m = moveMedia(m, '/c.wav', 0);
  assert.deepEqual(m.media!.map(x => x.path), ['/c.wav', '/a.png', '/b.png']);
  m = moveMedia(m, '/c.wav', 99);
  assert.deepEqual(m.media!.map(x => x.path), ['/a.png', '/b.png', '/c.wav']);
  assert.equal(m.media![0].note, 'Anna');
  assert.equal(moveMedia(m, '/missing.png', 0), m);
  assert.equal(moveMedia(m, '/a.png', 0), m);
});

test('a scene moves with its seamless chain; a drop inside a chain lands before the whole chain', () => {
  const m = made();
  assert.deepEqual(sceneGroup(m, 'seg-3'), ['seg-2', 'seg-3']);
  assert.deepEqual(sceneGroup(m, 'seg-4'), ['seg-4']);
  // Dragging the continued scene moves its chain.
  assert.deepEqual(ids(moveScene(m, 'seg-3', null)), ['seg-1', 'seg-4', 'seg-2', 'seg-3']);
  // seg-4 dropped "before seg-3" lands before seg-2 (the chain is never split).
  const n = moveScene(m, 'seg-4', 'seg-3');
  assert.deepEqual(ids(n), ['seg-1', 'seg-4', 'seg-2', 'seg-3']);
  assert.equal(n.items.find(i => i.id === 'seg-3')!.continuous, true);
  assert.equal(manifestProblem(n), undefined);
  // Before itself / inside its own chain: nothing changes.
  assert.equal(moveScene(m, 'seg-2', 'seg-3'), m);
  assert.equal(moveScene(m, 'seg-1', 'seg-2'), m);
});

test('made clips stay made; the joined film goes outdated and is joined in the new order', () => {
  const n = moveScene(made(), 'seg-4', 'seg-1');
  assert.deepEqual(ids(n), ['seg-4', 'seg-1', 'seg-2', 'seg-3']);
  assert.deepEqual(n.items.filter(i => i.kind === 'segment').map(i => i.state), ['done', 'done', 'done', 'done']);
  assert.notEqual(n.items.find(i => i.id === 'final')!.state, 'done');
  assert.deepEqual(n.items.find(i => i.id === 'final')!.deps, ['seg-4', 'seg-1', 'seg-2', 'seg-3']);
  const plan = assemblyPlan(n);
  assert.ok(plan.ok);
  assert.deepEqual(plan.ok && plan.clips.map(c => c.id), ['seg-4', 'seg-1', 'seg-2', 'seg-3']);
});

test('a scene that was first and marked continuous starts its own chain wherever it goes', () => {
  let m = made();
  m = { ...m, items: m.items.map(i => i.id === 'seg-1' ? { ...i, continuous: true } : i) };
  const n = moveScene(m, 'seg-1', null);
  assert.deepEqual(ids(n), ['seg-2', 'seg-3', 'seg-4', 'seg-1']);
  assert.equal(n.items.find(i => i.id === 'seg-1')!.continuous, false);
});

test('in H3 music-reference mode every made scene whose place in the film moved goes outdated (its track slice moved), a seamless chain does not', () => {
  let m = made();
  m = setMusicFile(m, '/song.wav');
  if (!m.items.some(i => i.kind === 'score')) m = { ...m, items: [...m.items, newItem('score', 'score', 'Score', ['final'])] };
  m = setMix(m, { mode: 'h3-reference' });
  // Made with the music.
  m = { ...m, items: m.items.map(i => i.kind === 'segment' ? { ...i, state: 'done' as const } : i) };
  // seg-1 (5 s) and seg-4 (6 s) swap ends; the chain seg-2/seg-3 shifts by 1 s, but it has no slice and could not be made again.
  const n = moveScene(m, 'seg-4', 'seg-1');
  const state = (id: string) => n.items.find(i => i.id === id)!.state;
  assert.deepEqual(['seg-4', 'seg-1', 'seg-2', 'seg-3'].map(state), ['stale', 'stale', 'done', 'done']);
  // A move that keeps a scene's start keeps it made.
  const o = moveScene(m, 'seg-4', 'seg-2');
  assert.deepEqual(ids(o), ['seg-1', 'seg-4', 'seg-2', 'seg-3']);
  assert.equal(o.items.find(i => i.id === 'seg-1')!.state, 'done');
});

test('a medium kept in every scene rides along into new, planned and made-again scenes, but never into made or locked ones', async () => {
  const { addMedia, addScene, completeItem, newMovie, sceneFiles, setEverywhere, setLocked, setSceneInputs } = await import('../src/lib/movieManifest.ts');
  const { applyPlan } = await import('../src/lib/movieStory.ts');
  const base = addMedia(newMovie('k', 'Movie', 10), [{ path: '/p/hero.png', media: 'image' }]);
  const two = addScene(addScene(base, 5), 4);
  // Marking it puts it into both scenes as a reference and picks a character label; a picture with a label keeps it.
  const { movie: kept, skipped } = setEverywhere(two, '/p/hero.png', true);
  assert.deepEqual(skipped, []);
  assert.equal(kept.media?.[0].everywhere, true);
  assert.equal(kept.media?.[0].label, 'character-1');
  for (const s of kept.items.filter(i => i.kind === 'segment')) assert.deepEqual(sceneFiles(s), ['/p/hero.png']);
  // A new scene takes it; scenes that already have it are not touched again.
  const three = addScene(kept, 4);
  assert.equal(three.items.filter(i => i.kind === 'segment').map(s => sceneFiles(s).length).join(), '1,1,1');
  // Off is off: the mark goes, the placements stay.
  const off = setEverywhere(kept, '/p/hero.png', false).movie;
  assert.equal(off.media?.[0].everywhere, undefined);
  assert.equal(off.items.filter(i => i.kind === 'segment' && sceneFiles(i).includes('/p/hero.png')).length, 2);
  // A made scene and a locked scene keep what they have; the planned ones get it.
  let mixed = addScene(addScene(addScene(newMovie('k', 'Movie', 15), 5), 5), 5);
  mixed = completeItem(mixed, 'seg-1', { outputId: '/o/1.mp4' });
  mixed = setLocked(setLocked(mixed, 'seg-2', true), 'seg-2', true);
  mixed = addMedia(mixed, [{ path: '/p/hero.png', media: 'image' }]);
  mixed = setEverywhere(mixed, '/p/hero.png', true).movie;
  const segs = (m: typeof mixed) => m.items.filter(i => i.kind === 'segment').map(s => sceneFiles(s).length);
  assert.deepEqual(segs(mixed), [0, 0, 1], 'the made scene and the locked scene are left alone; the new planned one takes the hero');
  // A plan puts it into the scenes it writes, and a scene's first/last frame becomes a reference everywhere.
  let plan = addMedia(newMovie('k', 'Movie', 10), [{ path: '/p/hero.png', media: 'image' }]);
  plan = setEverywhere(addScene(plan, 5), '/p/hero.png', true).movie;
  const applied = applyPlan(plan, { title: 't', lore: 'L', segments: [{ title: 'A', prompt: 'a', seconds: 5, transition: 'cut' }, { title: 'B', prompt: 'b', seconds: 5, transition: 'blend' }] }, 'suggest');
  assert.deepEqual(applied.items.filter(i => i.kind === 'segment').map(s => sceneFiles(s).length), [1, 1]);
  assert.equal(applied.items.filter(i => i.kind === 'segment').every(s => (s.inputs?.refs ?? []).every(r => r.label === 'character-1')), true);
  // MiniMax H3's counts: a scene already full of references is skipped instead of dropping one of the user's.
  let full = addMedia(newMovie('k', 'Movie', 10), [{ path: '/p/hero.png', media: 'image' }]);
  full = addScene(addScene(full, 5), 5);
  const refs = Array.from({ length: 12 }, (_, n) => ({ path: `/p/r${n}.png`, media: 'image' as const, mediaMode: 'video' as const, second: 0, strength: 1 }));
  full = setSceneInputs(full, 'seg-1', { refs });
  const res = setEverywhere(full, '/p/hero.png', true).movie;
  assert.deepEqual(res.items.filter(i => i.kind === 'segment').map(s => sceneFiles(s).length), [12, 1]);
  assert.equal(res.media?.[0].everywhere, true);
});
