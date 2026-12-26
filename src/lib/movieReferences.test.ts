import { describe, expect, it } from 'vitest';
import { addScene, completeItem, manifestProblem, newMovie, parseManifest, reviseItem, sceneDials, serializeManifest, setMovieDials, setMovieModel, setMovieRefmods, setSceneDials, setSceneInputs, setSceneRefmods, setMix, setMusicFile, setShotModel, assignMedia, addMedia, setTransition, setFileSeconds, type MovieManifest, type SceneRefMod } from './movieManifest';
import { chainHandoff, chainOf } from './movieChainRun';
import { shotHandoff, shotPrompt } from './movieSegments';
import { sceneForgeRequest } from './movieForge';
import { applyPlan } from './movieStory';
import { outlineRequest } from './moviePlanSteps';
import { wizardDraft } from '../features/studio/wizardDraft';
import type { WizardHandoff } from './wizards';

const mod = (name: string, description = '', kinds?: string[]): SceneRefMod => ({ name, strength: 1, description, ...(kinds ? { kinds } : {}) });
const look = { dial: 'dials/h3_aura.safetensors', strength: 1.5, on: true }, curve = { dial: 'dials/h3_evil_cold.safetensors', strength: 1, on: true, time: { type: 'keys' as const, unit: 'seconds' as const, points: [[0, 0], [3, 2]] as [number, number][] } };
const movie = (scenes = 2): MovieManifest => { let m = newMovie('m', 'M'); for (let n = 0; n < scenes; n++) m = reviseItem(addScene(m, 5), `seg-${n + 1}`, { text: `Scene ${n + 1}.` }); return m; };
const H3 = { name: 'h3', path: '/h3' }, src = (p: string) => p;
const hand = (m: MovieManifest, id: string, track?: { path: string; seconds: number }) => { const r = shotHandoff(m, id, H3, true, src, undefined, track); if ('blocked' in r) throw new Error(`${r.blocked} ${r.detail ?? ''}`); return r.handoff; };
const scene = (m: MovieManifest, id = 'seg-1') => m.items.find(i => i.id === id)!;

describe('RefMods', () => {
  it('makes a scene a reference take and names the RefMod in its prompt', () => {
    const m = setSceneRefmods(movie(), 'seg-1', [mod('Tria', 'a red-haired woman')]), h = hand(m, 'seg-1');
    expect(h.pipeline).toBe('ref2v'); expect(h.refmods).toEqual([mod('Tria', 'a red-haired woman')]);
    expect(h.positive).toBe('subject_definitions:\n<Subject 1> is a red-haired woman, whose look comes from <RefMod 1>.\n\nsummary:\n[reference generation] The target video uses the saved references.\n\nretention_analysis:\n<Subject 1>: fully_preserved — the look from <RefMod 1> stays the same in every shot.\n\ndetailed_description:\nScene 1.\n\noverall_soundscape:\n\n\nnon_diegetic_music:\nN/A');
    expect(hand(m, 'seg-2')).toMatchObject({ pipeline: 't2v', refmods: [] });
    expect(parseManifest(serializeManifest(m))).toEqual(m);
    const d = wizardDraft({ ...h, n: 1 } as WizardHandoff, () => null, () => 'k')!;
    expect(d.refmods).toEqual([mod('Tria', 'a red-haired woman')]); expect(d.dials).toEqual([]);
  });
  it('gives the movie\'s RefMods to every scene behind its own, but not to one with a frame', () => {
    let m = setMovieRefmods(setSceneRefmods(movie(3), 'seg-1', [mod('Moth')]), [mod('Tria', 'the singer'), mod('Moth')]);
    m = setSceneInputs(m, 'seg-3', { first: { path: '/a.png', media: 'image' } });
    expect(hand(m, 'seg-1').refmods!.map(r => r.name)).toEqual(['Moth', 'Tria']);
    expect(hand(m, 'seg-2').refmods!.map(r => r.name)).toEqual(['Tria', 'Moth']);
    expect(hand(m, 'seg-3')).toMatchObject({ pipeline: 'i2v', refmods: [] });
    expect(setMovieRefmods(m, []).refmods).toBeUndefined();
    expect(outlineRequest(m, { min: 2, max: 15 }, 'suggest').user).toContain('- saved reference: the singer');
  });
  it('keeps a mentioned tag, fills the Director\'s own section and refuses a tag without a RefMod', () => {
    let m = setSceneRefmods(movie(), 'seg-1', [mod('A'), mod('B', 'a hat')]);
    m = reviseItem(m, 'seg-1', { text: '<RefMod 1> walks.' });
    expect(hand(m, 'seg-1').positive).toContain('detailed_description:\n<RefMod 1> walks.'); expect(hand(m, 'seg-1').positive).toContain('<Subject 2> is a hat, whose look comes from <RefMod 2>.');
    const forged = reviseItem(m, 'seg-1', { text: 'subject_definitions:\n<Subject 1> <RefMod 1>\n\nsummary:\nx', forged: true });
    expect(shotPrompt(forged, scene(forged))).toBe('subject_definitions:\n<RefMod 2> is a saved reference used in this video: a hat.\n<Subject 1> <RefMod 1>\n\nsummary:\nx');
    const stray = reviseItem(m, 'seg-1', { text: '<RefMod 3> walks.' });
    expect(shotHandoff(stray, 'seg-1', H3, true, src)).toEqual({ blocked: 'wizards.movie.shot.refmodTag', detail: '<RefMod 3>' });
  });
  it('shares one numbered list in a seamless chain', () => {
    let m = setSceneRefmods(setSceneRefmods(movie(), 'seg-1', [mod('A')]), 'seg-2', [mod('B')]);
    m = setTransition(reviseItem(m, 'seg-2', { text: '<RefMod 1> turns.' }), 'seg-2', 'seamless');
    const c = chainOf(m, 'seg-1')!, r = chainHandoff(m, c.chain, c.index, H3, true, src);
    if ('blocked' in r) throw new Error(r.blocked);
    expect(r.handoff.refmods!.map(x => x.name)).toEqual(['A', 'B']); expect(r.handoff.pipeline).toBe('ref2v');
    expect(r.handoff.continuity!.plan.steps[1].action).toContain('detailed_description:\n<RefMod 2> turns.');
    expect(r.handoff.continuity!.plan.steps[1].action).not.toContain('<RefMod 1>');
  });
  it('is enough for the song: a singer needs no picture then, a voice alone does', () => {
    const song = (kinds?: string[]) => setMix(setMusicFile(setMovieRefmods(movie(), [mod('Tria', '', kinds)]), '/s.flac'), { mode: 'song' }), track = { path: '/s.flac', seconds: 10 };
    expect(hand(song(['image']), 'seg-2', track)).toMatchObject({ pipeline: 'ref2v', audioRef: { trimStart: 5, trimEnd: 10 } });
    expect(shotHandoff(song(['audio']), 'seg-2', H3, true, src, undefined, track)).toMatchObject({ blocked: 'wizards.movie.shot.audioNeedsPicture' });
    const f = sceneForgeRequest(song(['image']), 'seg-1', { model: 'x', detail: 3, creativity: 'balanced', shots: 1, seePictures: false, canvas: { width: 1024, height: 576 }, toSrc: src });
    if ('blocked' in f) throw new Error(f.blocked);
    expect(f.request.mode).toBe('REF2VA'); expect(f.request.brief).toContain('<RefMod 1>'); expect(f.request.references.map(r => r.kind)).toEqual(['audio']);
  });
  it('survives media placement and plans, never stands beside frames, and leaves with the model family', () => {
    let m = addMedia(setSceneRefmods(movie(), 'seg-1', [mod('A')]), [{ path: '/p.png', media: 'image' }]);
    expect(assignMedia(m, '/p.png', ['seg-1'], 'first').refused).toEqual(['seg-1']);
    m = assignMedia(m, '/p.png', ['seg-1']).movie;
    expect(scene(m).inputs).toMatchObject({ refs: [{ path: '/p.png' }], refmods: [{ name: 'A' }] });
    const planned = applyPlan(m, { lore: 'L', segments: [{ title: 'One', prompt: 'p', seconds: 5, continuous: false, dialogue: [], inputs: [{ media: '/p.png', role: 'first' }] }, { title: 'Two', prompt: 'q', seconds: 5, continuous: false, dialogue: [] }] }, { replan: true });
    expect(scene(planned).inputs!.refmods).toEqual([mod('A')]); expect(manifestProblem(planned)).toBeUndefined();
    expect(() => setSceneInputs(m, 'seg-2', { first: { path: '/a.png', media: 'image' }, refmods: [mod('A')] })).toThrow();
    expect(manifestProblem({ ...m, refmods: [mod('A'), mod('A')] })).toBe('bad RefMods');
    const ltx = setShotModel(setSceneDials(m, 'seg-1', [look]), 'seg-1', 'ltx.safetensors', 'ltx-2');
    expect(scene(ltx).inputs).toBeUndefined(); expect(scene(ltx).dials).toBeUndefined();
  });
});

it('a full-length scene never asks for a hair more than 15 s of the song', () => {
  let odd = 0;
  for (let f = 48; f <= 360; f++) {
    let m = setMusicFile(setMovieRefmods(addScene(addScene(newMovie('m', 'M'), f / 24), 15), [mod('Tria')]), '/s.flac');
    m = setMix(m, { mode: 'song' });
    const a = hand(m, 'seg-2', { path: '/s.flac', seconds: 60 }).audioRef!;
    if (a.trimEnd - a.trimStart !== 15) odd++;
    expect(a.trimEnd - a.trimStart).toBeLessThanOrEqual(15); expect(a.trimEnd - a.trimStart).toBeGreaterThan(14.998);
  }
  expect(odd).toBeGreaterThan(0);
});

describe('dials', () => {
  it('gives every scene the movie\'s dials unless it has its own', () => {
    let m = setMovieDials(movie(3), [look]);
    m = setSceneDials(setSceneDials(m, 'seg-2', [curve]), 'seg-3', []);
    expect([1, 2, 3].map(n => hand(m, `seg-${n}`).dials)).toEqual([[look], [curve], []]);
    expect(parseManifest(serializeManifest(m))).toEqual(m);
    expect(sceneDials(setMovieModel(m, 'ltx', 'ltx-2'), {})).toEqual([]);
    expect(manifestProblem(setMovieDials(m, [{ dial: '../x.safetensors', strength: 1 }]))).toBe('bad render settings');
  });
  it('outdates a made scene only for its own dials', () => {
    const made = completeItem(movie(), 'seg-1', { outputId: '/o/1.mp4' });
    expect(scene(setMovieDials(made, [look])).state).toBe('done');
    expect(scene(setSceneDials(made, 'seg-1', [look])).state).toBe('planned');
  });
  it('hands empty lists over, so Generate\'s own rack never steers a scene', () => {
    expect(hand(movie(), 'seg-1')).toMatchObject({ dials: [], refmods: [] });
    expect(setFileSeconds(movie(), '/none', 5)).toEqual(movie());
  });
});
