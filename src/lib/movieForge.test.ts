import { expect, it } from 'vitest';
import { completeItem, newMovie, setBrief, setSceneInputs, type MovieManifest } from './movieManifest';
import { applyPlan } from './movieStory';
import { forgeCanvas, sceneBrief, sceneForgeRequest, sceneWriter } from './movieForge';
import { shotPrompt } from './movieSegments';

const film = (): MovieManifest => {
  const m = applyPlan(setBrief(newMovie('f', 'F'), { story: 's' }), { lore: 'l', segments: [
    { title: 'A', prompt: 'Anna opens the door.', seconds: 5, continuous: false, dialogue: [], exit: 'the door is open' },
    { title: 'B', prompt: 'Anna steps through.', seconds: 4, continuous: true, dialogue: [{ speaker: 'Anna', line: 'Hello?', delivery: 'whisper' }] },
  ] });
  return { ...m, media: [{ path: '/in/anna.png', media: 'image', label: 'character-1', note: 'Anna, red coat' }, { path: '/in/hall.png', media: 'image', label: 'place', note: 'a dark hall' }, { path: '/elsewhere/x.png', media: 'image' }] };
};
const settings = { model: 'm', detail: 5, creativity: 'balanced', shots: 'Auto' as const, seePictures: false, canvas: { width: 1152, height: 672 }, inputRoot: '/in', outputRoot: '/out', toSrc: (p: string) => `asset://${p}` };

it('MiniMax H3 scenes are written by the Director; other families have no writer yet', () => {
  expect(sceneWriter('minimax-h3')).toBe('h3');
  expect(sceneWriter('sdxl')).toBeNull();
});

it('the brief carries what happens, the seamless join from the previous end, the states and the spoken lines', () => {
  const m = film();
  expect(sceneBrief(m, m.items.find(i => i.id === 'seg-2')!)).toBe('Anna steps through.\nThis shot continues the previous shot seamlessly, in the same take, from: the door is open.\nAnna says: "Hello?" (whisper).');
});

it('references become the Director\'s labelled pictures with Cast cards from their notes; frames give the frame modes; no inputs is text-to-video', () => {
  let m = setSceneInputs(film(), 'seg-1', { refs: [
    { path: '/in/anna.png', media: 'image', mediaMode: 'video', second: 0, strength: 1, label: 'character-1', instructions: 'her coat' },
    { path: '/in/hall.png', media: 'image', mediaMode: 'video', second: 0, strength: 1, label: 'place' },
    { path: '/elsewhere/x.png', media: 'image', mediaMode: 'video', second: 0, strength: 1, label: 'style' },
  ] });
  const r = sceneForgeRequest(m, 'seg-1', settings);
  if ('blocked' in r) throw new Error(r.blocked);
  expect(r.request).toMatchObject({ mode: 'REF2VA', easy: true, duration: 5, output_canvas: { width: 1152, height: 672 }, cast: { 1: 'Anna, red coat', place: 'a dark hall' } });
  // A picture outside the input/output folders keeps its file, to be uploaded when the request is sent.
  expect(r.request.references.map(x => [x.path ?? x.local, x.easy_role, x.instructions])).toEqual([['anna.png', 'character-1', 'her coat'], ['hall.png', 'place', undefined], ['/elsewhere/x.png', 'style', undefined]]);
  m = setSceneInputs(film(), 'seg-1', { first: { path: '/out/start.png', media: 'image' } });
  const f = sceneForgeRequest(m, 'seg-1', settings);
  expect('request' in f && [f.request.mode, f.request.references[0].path, f.request.references[0].role]).toEqual(['I2VA', 'start.png [output]', 'keyframe']);
  const none = sceneForgeRequest(film(), 'seg-1', settings);
  expect('request' in none && [none.request.mode, none.request.references]).toEqual(['T2VA', []]);
  expect(sceneForgeRequest(film(), 'nope', settings)).toEqual({ blocked: 'noScene' });
  expect(forgeCanvas(undefined)).toEqual({ width: 1024, height: 768 });
});

it('a Prompt Forge prompt goes to Generate as it is; a planner text still gets its states and lines added', () => {
  const m = film();
  const b = m.items.find(i => i.id === 'seg-2')!;
  expect(shotPrompt(m, b)).toBe('Anna steps through. Anna says: "Hello?" (whisper).');
  expect(shotPrompt(m, { ...b, text: 'Forged.', forged: true })).toBe('Forged.');
  expect(completeItem(m, 'seg-1', { outputId: '/o.mp4' })).toBeTruthy();
});
