import { describe, expect, it } from 'vitest';
import { alignLyrics, applySongCut, cutSong, heardLines, parseTimed, plainLines, singsIn, songSpan, sungIn, sungLines, timedText, wordsBetween, type SongMap, type SongWord } from './movieSong';
import { addMedia, manifestProblem, musicPerScene, newMovie, reviseItem, setLocked, setMusicFile, setSceneSeconds, songMode, completeItem, type MovieManifest } from './movieManifest';
import { shotHandoff, shotPrompt, withCopiedSong } from './movieSegments';
import { assembleMovie, assemblyPlan, type AssembleDeps } from './movieAssemble';
import { mixPlan, setMusicFields } from './movieMusic';
import { nextMovieStep } from './movieRun';
import { forgedPatch, forgePrint, needsForge, sceneForgeRequest } from './movieForge';
import { existingSceneContext, outlineRequest, sceneRequest } from './moviePlanSteps';
import { h3ActualSeconds } from './movieStory';

const LIMITS = { min: 2, max: 15 };
const map = (seconds: number, bar = 2, turns: number[] = []): SongMap => ({
  seconds, bpm: 240 / bar, beats: Array.from({ length: Math.floor(seconds / bar * 4) }, (_, n) => n * bar / 4),
  bars: Array.from({ length: Math.floor(seconds / bar) }, (_, n) => ({ at: n * bar, change: turns.includes(n * bar) ? 1 : 0.1 })),
});
const TIMED = '[00:01.00] Lights on the water\n[00:09.00] We run away tonight\n[00:20.00] Nobody knows my name';
const movie = (seconds = 30, timed = TIMED): MovieManifest => {
  let m = addMedia(newMovie('m', 'Video'), [{ path: '/p/singer.png', media: 'image', note: 'a red-haired woman' }]);
  m = setMusicFields(setMusicFile(m, '/s/song.flac'), { timed });
  const r = applySongCut(m, [192, 192, 336]);
  if ('refused' in r) throw new Error(r.refused);
  expect(seconds).toBe(30);
  return r.movie;
};
const scenes = (m: MovieManifest) => m.items.filter(i => i.kind === 'segment');
const src = (p: string) => p;

describe('lyrics', () => {
  it('reads and writes times line by line', () => {
    expect(parseTimed('[00:12.50] Hello <00:13.00> there\n[Chorus]\nno time\n[01:02] [00:05.1] twice')).toEqual([{ at: 5.1, text: 'twice' }, { at: 12.5, text: 'Hello there', marks: [[1, 13]] }, { at: 62, text: 'twice' }]);
    expect(timedText([{ at: 72.345, text: 'x' }])).toBe('[01:12.35] x');
    const fine = '[00:01.00] one two three <00:04.00> four five <00:05.00>';
    expect(timedText(parseTimed(fine))).toBe(fine);
    expect(wordsBetween(parseTimed(fine), 0, 3)).toBe('one two'); expect(wordsBetween(parseTimed(fine), 4, 9)).toBe('four five');
    expect(plainLines(fine)).toEqual(['one two three four five']);
    expect(plainLines('[Verse 1]\n[00:01.00] One\n\nTwo [x2]\n---')).toEqual(['One', 'Two']);
  });
  const heard: SongWord[] = [[1, 1.3, 'Kaya'], [1.3, 1.6, "flippin'"], [1.6, 2, 'blonde'], [2, 2.4, 'hair,'], [4, 4.4, 'Ferry'], [4.4, 4.8, 'floats'], [4.8, 5, 'in'], [5, 5.3, 'from'], [5.3, 6, 'space'], [9, 9.4, 'the'], [9.4, 10, 'end']];
  it('keeps the known words and takes only the times from what was heard', () => {
    const r = alignLyrics(heard, '[Verse 1]\nKaia flipping blonde hair\nPhatty floats in from space\nNever recognised here\nThe end');
    expect(r.matched).toBe(true);
    expect(r.lines.map(l => l.text)).toEqual(['Kaia flipping blonde hair', 'Phatty floats in from space', 'Never recognised here', 'The end']);
    expect(r.lines[0].at).toBeCloseTo(1, 1);
    expect(r.lines[1].at).toBeCloseTo(4.1, 1);
    expect(r.lines[2].at).toBeGreaterThan(4.1); expect(r.lines[2].at).toBeLessThan(9);
    expect(r.lines[3].at).toBe(9);
  });
  it('adds a line that is sung again but written once', () => {
    const again: SongWord[] = [...heard, [14, 14.4, 'floats'], [14.4, 14.8, 'in'], [14.8, 15, 'space']];
    expect(alignLyrics(again, 'Kaia flipping blonde hair\nPhatty floats in from space\nThe end').lines.map(l => [Math.round(l.at), l.text]))
      .toEqual([[1, 'Kaia flipping blonde hair'], [4, 'Phatty floats in from space'], [9, 'The end'], [14, 'floats in space']]);
  });
  it('uses what was heard when the known lyrics belong to another song', () => {
    const r = alignLyrics(heard, 'Completely different words of some other song entirely');
    expect(r.matched).toBe(false);
    expect(r.lines).toEqual(heardLines(heard));
    expect(r.lines.map(l => l.text)).toEqual(["Kaya flippin' blonde hair,", 'Ferry floats in from space', 'the end']);
  });
  it('places languages written without spaces', () => {
    const r = alignLyrics([[2, 3, '夜空'], [3, 4, 'の星'], [8, 9, 'さよなら']], '夜空の星\nさよなら');
    expect(r.lines.map(l => Math.round(l.at))).toEqual([2, 8]);
  });
  it('gives each word to the scene it is heard in', () => {
    const lines = parseTimed('[00:01.00] one two three four\n[00:04.00] five six');
    expect(wordsBetween(lines, 0, 2.2)).toBe('one two');
    expect(wordsBetween(lines, 2.2, 10)).toBe('three four / five six');
    expect(wordsBetween(lines, 10, 20)).toBe('');
  });
});

describe('cutting', () => {
  it('fills the song exactly, on bars, near the wanted length', () => {
    const cut = cutSong(map(109.4), 7, LIMITS);
    expect(cut.reduce((a, b) => a + b, 0)).toBe(Math.floor(109.4 * 24));
    let t = 0;
    for (const f of cut.slice(0, -1)) { expect(f).toBeGreaterThanOrEqual(48); expect(f).toBeLessThanOrEqual(360); t += f; expect(t % 48).toBe(0); }
    const usual = cut.reduce((a, b) => a + b, 0) / cut.length / 24;
    expect(usual).toBeGreaterThan(5); expect(usual).toBeLessThan(9);
  });
  it('prefers the bar where the song turns, and not the middle of a line', () => {
    const starts = (cut: number[]) => cut.reduce<number[]>((a, f) => [...a, (a.at(-1) ?? 0) + f / 24], []);
    expect(starts(cutSong(map(40, 2, [10, 24]), 7, LIMITS))).toEqual(expect.arrayContaining([10, 24]));
    const sung = [{ at: 5, text: 'a b c d e f g h' }];
    expect(starts(cutSong(map(14), 6, LIMITS, sung))).not.toContain(6);
  });
  it('copes without a pulse, with very long songs and with none', () => {
    const none: SongMap = { seconds: 30, bpm: null, beats: [], bars: [] };
    expect(cutSong(none, 7, LIMITS).reduce((a, b) => a + b, 0)).toBe(720);
    const long = cutSong(map(890), 4, LIMITS);
    expect(long.length).toBeLessThanOrEqual(60); expect(long.reduce((a, b) => a + b, 0)).toBe(890 * 24);
    expect(cutSong(map(1), 7, LIMITS)).toEqual([]);
    expect(cutSong(map(901), 7, LIMITS)).toEqual([]);
  });
});

describe('the movie', () => {
  it('becomes a music video with the singer in every scene', () => {
    const m = movie();
    expect(manifestProblem(m)).toBeUndefined();
    expect(songMode(m)).toBe(true); expect(musicPerScene(m)).toBe(true);
    expect(scenes(m).map(s => s.seconds)).toEqual([8, 8, 14]);
    expect(scenes(m).every(s => s.inputs?.refs?.[0].path === '/p/singer.png')).toBe(true);
    expect(songSpan(m, scenes(m)[1].id)).toEqual({ from: 8, to: 16 });
    expect(scenes(m).map(s => sungIn(m, s.id))).toEqual(['Lights on the water', 'We run away tonight', 'Nobody knows my name']);
    expect(setMusicFile(m, '/s/other.flac').items.find(i => i.kind === 'music')!.timed).toBeUndefined();
  });
  it('keeps texts of existing scenes, drops the rest and refuses locked ones', () => {
    let m = movie(); const id = scenes(m)[0].id;
    m = reviseItem(m, id, { text: 'on the pier' });
    const r = applySongCut(m, [360, 360]);
    expect('movie' in r && scenes(r.movie).map(s => [s.text, s.seconds])).toEqual([['on the pier', 15], ['', 15]]);
    expect(applySongCut(setLocked(m, id, true), [360, 360])).toEqual({ refused: 'locked' });
  });
  const hand = (m: MovieManifest, n: number) => shotHandoff(m, scenes(m)[n].id, { name: 'h3', path: '/h3' }, true, src, undefined, { path: '/s/song.flac', seconds: 30 });
  it('hands each scene its own part of the song and its words', () => {
    const m = reviseItem(movie(), scenes(movie())[1].id, { text: 'She runs.' }), r = hand(m, 1);
    if (!('handoff' in r)) throw new Error(r.blocked);
    expect(r.handoff.pipeline).toBe('ref2v');
    expect(r.handoff.audioRef).toMatchObject({ trimStart: 8, trimEnd: 16 });
    expect(r.handoff.positive).toContain('<Audio 1> is the song itself'); expect(r.handoff.positive).toContain('At 1.0 seconds: <d>We run away tonight</d>');
    expect(r.handoff.positive).toContain('[reference generation + audio reuse]'); expect(r.handoff.positive).toMatch(/retention_analysis:[^]*<Audio 1>: fully_copy/);
  });
  it('sends no song into a scene without singing', () => {
    const quiet = reviseItem(movie(), scenes(movie())[0].id, { sings: false });
    expect(manifestProblem(quiet)).toBeUndefined();
    const r = hand(quiet, 0);
    expect('handoff' in r && r.handoff.audioRef).toBeUndefined();
    expect(shotPrompt(quiet, scenes(quiet)[0])).not.toContain('Audio');
    const instrumental = movie(30, '[00:01.00] Lights on the water');
    expect(scenes(instrumental).map(s => singsIn(instrumental, s))).toEqual([true, false, false]);
    const unknown = movie(30, '');
    expect(scenes(unknown).every(s => singsIn(unknown, s))).toBe(true);
  });
  it('tells the planner and the prompt writer the words', () => {
    const m = reviseItem(movie(), scenes(movie())[1].id, { text: 'She runs.' }), id = scenes(m)[1].id;
    const outline = outlineRequest(m, LIMITS, 'write');
    expect(outline.system).toContain('MUSIC VIDEO'); expect(outline.user).toContain('sung here: "We run away tonight"');
    expect(sceneRequest(existingSceneContext(m, id, 'a picture')!, 8192).user).toContain('The song: sung here: "We run away tonight"');
    const f = sceneForgeRequest(m, id, { model: 'x', detail: 3, creativity: 'balanced', shots: 1, seePictures: true, canvas: { width: 1024, height: 576 }, toSrc: src });
    if ('blocked' in f) throw new Error(f.blocked);
    expect(f.request.mode).toBe('REF2VA'); expect(f.request.easy).toBe(false);
    expect(f.request.references.map(r => r.kind)).toEqual(['image', 'audio']);
    expect(f.request.references[1].duration_seconds).toBe(8);
    expect(f.request.brief).toContain('"We run away tonight"'); expect(f.request.brief).toContain('character 1: a red-haired woman');
  });
  it('cuts every clip to its place and puts the song itself under the film', async () => {
    let m = movie();
    // H3 clips are never shorter than asked, so there is always enough to cut.
    for (let f = 48; f <= 360; f++) expect(Math.round(h3ActualSeconds(f / 24, false) * 24)).toBeGreaterThanOrEqual(f);
    for (const s of scenes(m)) m = completeItem(m, s.id, { outputId: `/o/${s.id}.mp4`, seconds: s.seconds });
    expect(assemblyPlan(m)).toMatchObject({ ok: true, expectedSeconds: 30 });
    let asked: unknown;
    const no = async () => { throw new Error('not used'); };
    const r = await assembleMovie(m, { inspect: no, upload: no, preflight: no, epoch: no, run: no, wait: no, stitch: async (q: unknown) => { asked = q; return { path: '/o/film.mp4', seconds: 30 }; } } as unknown as AssembleDeps, () => true);
    expect(asked).toMatchObject({ blends: [null, null], trims: [8, 8, 14] }); expect(r.mismatch).toBe(false);
    m = completeItem(m, 'final', { outputId: '/o/film.mp4', seconds: 30 });
    expect(nextMovieStep(m, { musicModel: false, canStitch: true })).toEqual({ kind: 'mix' });
    expect(mixPlan(m)).toMatchObject({ ok: true, music: '/s/song.flac', mix: { mode: 'song' } });
  });
  it('outdates the scenes after one whose length changed', () => {
    let m = movie();
    for (const s of scenes(m)) m = completeItem(m, s.id, { outputId: `/o/${s.id}.mp4` });
    expect(scenes(setSceneSeconds(m, scenes(m)[1].id, 7)).map(s => s.state)).toEqual(['done', 'planned', 'stale']);
  });
  it('gives the Director the song as a copied track with the lines at their times in the scene', () => {
    const m = reviseItem(movie(30, '[00:07.00] one two three four <00:10.00>\n[00:12.00] five \u201csix\u201d <00:13.00>'), 'seg-2', { text: 'She runs.' });
    expect(sungLines(m, 'seg-2')).toEqual([{ from: 0, to: 2, text: 'two three four' }, { from: 4, to: 5, text: 'five \u201csix\u201d' }]);
    const r = sceneForgeRequest(m, 'seg-2', { model: 'x', detail: 3, creativity: '', shots: 1, seePictures: true, canvas: { width: 1024, height: 576 }, toSrc: src });
    if ('blocked' in r) throw new Error(r.blocked);
    expect(r.request.brief).toContain('exactly the 8 s that play in this clip'); expect(r.request.brief).toContain('`<Audio 1>: fully_copy`'); expect(r.request.brief).toContain('`audio reuse`');
    expect(r.request.brief).toContain('0.0-2.0 "two three four"; 4.0-5.0 "five six"');
  });
  it('is written again when the length, the media or the sung words changed, not otherwise', () => {
    let m = reviseItem(movie(), 'seg-2', { text: 'She runs.' });
    expect(needsForge(m, 'seg-2')).toBe(true);
    m = reviseItem(m, 'seg-2', forgedPatch(m, 'seg-2', 'subject_definitions:\nx'));
    expect(manifestProblem(m)).toBeUndefined(); expect(needsForge(m, 'seg-2')).toBe(false);
    expect(needsForge(reviseItem(m, 'seg-1', { title: 'other' }), 'seg-2')).toBe(false);
    expect(needsForge(setSceneSeconds(m, 'seg-2', 7), 'seg-2')).toBe(true);
    expect(needsForge(setMusicFields(m, { timed: TIMED.replace('away', 'far') }), 'seg-2')).toBe(true);
    expect(forgePrint(m, 'seg-2')).toBe(m.items.find(i => i.id === 'seg-2')!.forgedFrom);
    expect(needsForge(reviseItem(m, 'seg-2', { text: 'detailed_description:\nmine', forged: undefined, draft: undefined, forgedFrom: undefined }), 'seg-2')).toBe(false);
  });
  it('corrects a prompt that only borrows from the song', () => {
    const p = withCopiedSong('subject_definitions:\n<Audio 1> is a song.\n\nsummary:\n[audio reference + reference generation] x\n\nretention_analysis:\n<Subject 1>: fully_preserved\n<Audio 1>: reference - voice only\n\ndetailed_description:\n[Shot 1] sings <Audio 1>: la\n\noverall_soundscape:\nWind.\n\nnon_diegetic_music:\nStrings.', '<Audio 1>');
    expect(p).toContain('[audio reuse + reference generation] x'); expect(p).toMatch(/<Subject 1>: fully_preserved\n<Audio 1>: fully_copy — /); expect(p).not.toContain('reference - voice');
    expect(p).toContain('[Shot 1] sings <Audio 1>: la'); expect(p).toContain('overall_soundscape:\n<Audio 1> is the only sound'); expect(p).toMatch(/non_diegetic_music:\nN\/A$/);
    expect(withCopiedSong(p, '<Audio 1>')).toBe(p); expect(withCopiedSong('plain', '<Audio 1>')).toBe('plain');
  });
});
