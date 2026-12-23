import { afterEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { completeItem, newMovie, setBrief, setSceneInputs, setShotModel, type MovieManifest } from './movieManifest';
import { applyPlan } from './movieStory';
import { forgeCanvas, ltxForgeRequest, sceneBrief, sceneForgeJob, sceneForgeRequest, sceneWriter } from './movieForge';
import { shotPrompt } from './movieSegments';

vi.mock('@tauri-apps/api/core', async original => ({ ...await original<typeof import('@tauri-apps/api/core')>(), invoke: vi.fn() }));
afterEach(() => { vi.mocked(invoke).mockReset(); });

const film = (): MovieManifest => {
  const m = applyPlan(setBrief(newMovie('f', 'F'), { story: 's' }), { lore: 'l', segments: [
    { title: 'A', prompt: 'Anna opens the door.', seconds: 5, continuous: false, dialogue: [], exit: 'the door is open' },
    { title: 'B', prompt: 'Anna steps through.', seconds: 4, continuous: true, dialogue: [{ speaker: 'Anna', line: 'Hello?', delivery: 'whisper' }] },
  ] });
  return { ...m, media: [{ path: '/in/anna.png', media: 'image', label: 'character-1', note: 'Anna, red coat' }, { path: '/in/hall.png', media: 'image', label: 'place', note: 'a dark hall' }, { path: '/elsewhere/x.png', media: 'image' }] };
};
const settings = { model: 'm', detail: 5, creativity: 'balanced', shots: 'Auto' as const, seePictures: false, canvas: { width: 1152, height: 672 }, inputRoot: '/in', outputRoot: '/out', toSrc: (p: string) => `asset://${p}` };

it('MiniMax H3 scenes are written by the Director, LTX scenes by the LTX writer; other families have no writer yet', () => {
  expect(sceneWriter('minimax-h3')).toBe('h3');
  expect([sceneWriter('ltx-2'), sceneWriter('ltx-2.5')]).toEqual(['ltx', 'ltx']);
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
  expect(r.request).toMatchObject({ mode: 'REF2VA', easy: true, duration: 5, cast: { 1: 'Anna, red coat', place: 'a dark hall' } });
  expect(r.request).not.toHaveProperty('output_canvas'); // H3 prompts carry no aspect ratio or resolution
  // A picture outside the input/output folders keeps its file, to be uploaded when the request is sent.
  expect(r.request.references.map(x => [x.path ?? x.local, x.easy_role, x.instructions])).toEqual([['anna.png', 'character-1', 'her coat'], ['hall.png', 'place', undefined], ['/elsewhere/x.png', 'style', undefined]]);
  // One motion survives the scene editor round trip and reaches the Forge request (it was rejected as an unknown key in 0.4.19).
  const motion = setSceneInputs(film(), 'seg-1', { refs: [{ path: '/in/spin.mp4', media: 'video', mediaMode: 'video', second: 0, strength: 1, videoRole: 'one_motion', who: [2], keep: 'the spin', trimStart: 1, trimEnd: 3, sourceDuration: 8 }] });
  const mr = sceneForgeRequest(motion, 'seg-1', settings);
  if ('blocked' in mr) throw new Error(mr.blocked);
  expect(mr.request.references).toEqual([expect.objectContaining({ kind: 'video', role: 'one_motion', who: [2], keep: 'the spin', duration_seconds: 2 })]);
  expect(() => setSceneInputs(film(), 'seg-1', { refs: [{ path: '/in/spin.mp4', media: 'video', mediaMode: 'video', second: 0, strength: 1, videoRole: 'dance' as 'motion' }] })).toThrow(/bad reference role/);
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

it('an LTX scene goes to the LTX writer with its text, lines, pictures in time order and length; pictures only when it opens on one', async () => {
  const key = (path: string, second: number) => ({ path, media: 'image' as const, mediaMode: 'video' as const, second, strength: 1 });
  let m = setShotModel(film(), 'seg-2', 'ltx.safetensors', 'ltx-2.5');
  m = setSceneInputs(m, 'seg-2', { first: { path: '/in/hall.png', media: 'image' }, refs: [key('/elsewhere/k2.png', 3), key('/in/anna.png', 1.5)], last: { path: '/out/end.png', media: 'image' } });
  const see = { ...settings, seePictures: true, creativityStep: 7 };
  const r = ltxForgeRequest(m, 'seg-2', see);
  if ('blocked' in r) throw new Error(r.blocked);
  expect(r.request).toEqual({ model: 'm', write_for: 'LTX 2.3', detail: 5, creativity: 7, idea: ['Anna steps through.', 'Anna says: "Hello?" (whisper).',
    'It opens on a given picture: a dark hall', 'About 1.5 s in, it reaches a given picture: Anna, red coat', 'About 3 s in, it reaches a given picture.', 'It ends on a given picture.', 'It lasts 4 seconds.'].join('\n') });
  vi.mocked(invoke).mockImplementation(async (command, args) => command === 'native_input_upload' ? 'deas-inputs/k2.png' : { prompt: 'Anna steps into the hall.', saw_images: 0, args });
  const job = sceneForgeJob(m, 'seg-2', see);
  if ('blocked' in job) throw new Error(job.blocked);
  const out = await job.run('http://b', '/env', 'id');
  expect(out.simple_prompt).toBe('Anna steps into the hall.');
  expect(out.warnings).toEqual([expect.stringContaining('cannot read pictures')]);
  const sent = vi.mocked(invoke).mock.calls.find(c => c[0] === 'native_forge')![1] as { route: string; body: { images: string[] } };
  expect([sent.route, sent.body.images]).toEqual(['write', ['hall.png', 'anna.png', 'deas-inputs/k2.png', 'end.png [output]']]);
  // Without See pictures, or without an opening picture (the writer reads the first one as the opening), nothing is attached.
  const none = (x: MovieManifest, s = see) => { const q = ltxForgeRequest(x, 'seg-2', s); return 'pictures' in q && q.pictures.length; };
  expect(none(m, { ...see, seePictures: false })).toBe(0);
  expect(none(setSceneInputs(m, 'seg-2', { last: { path: '/out/end.png', media: 'image' } }))).toBe(0);
  expect(sceneForgeJob(m, 'nope', see)).toEqual({ blocked: 'noScene' });
  expect(ltxForgeRequest(m, 'seg-1', see)).toEqual({ blocked: 'noWriter' }); // an H3 scene stays with the Director
});
