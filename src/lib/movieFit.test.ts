import { describe, expect, it } from 'vitest';
import { addScene, completeItem, newMovie, setFileSeconds, setLocked, setMusicFile, setWanted, songMode, setTransition, setSceneInputs, type MovieManifest } from './movieManifest';
import { addSongScene, applySongCut, cutSong, fitSong, removeSongScene, setSongSceneSeconds, type SongMap } from './movieSong';
import { autoScenes, checkOutline, filmLength, fitMovieToTrack, fitsTrack, fitToTrack, outlineRequest, trackGap, wantedFor } from './moviePlanSteps';
import { assemblyPlan } from './movieAssemble';
import { actualSeconds } from './movieStory';

const LIMITS = { min: 2, max: 15, step: 0.5 };
const map = (seconds: number, bar = 2): SongMap => ({ seconds, bpm: 240 / bar, beats: Array.from({ length: Math.floor(seconds / bar * 4) }, (_, n) => n * bar / 4), bars: Array.from({ length: Math.floor(seconds / bar) }, (_, n) => ({ at: n * bar, change: 0.1 })) });
const scenes = (m: MovieManifest) => m.items.filter(i => i.kind === 'segment'), frames = (m: MovieManifest) => scenes(m).map(s => Math.round(s.seconds! * 24)), sum = (x: number[]) => x.reduce((a, b) => a + b, 0);
const song = (seconds: number): MovieManifest => {
  const r = applySongCut(setFileSeconds(setMusicFile(newMovie('s', 'S'), '/s.flac'), '/s.flac', seconds), cutSong(map(seconds), 'auto', LIMITS));
  if ('refused' in r) throw new Error(r.refused);
  expect(songMode(r.movie)).toBe(true);
  return r.movie;
};
const film = (count: number, seconds = 5) => { let m = newMovie('f', 'F'); for (let n = 0; n < count; n++) m = addScene(m, seconds); return m; };
const withTrack = (m: MovieManifest, seconds: number) => setFileSeconds(setMusicFile(m, '/t.flac'), '/t.flac', seconds);

describe('automatic cut', () => {
  it('makes the fewest scenes that fill the song to the frame', () => {
    for (let s = 2; s <= 900; s += 6.37) {
      const cut = cutSong(map(s), 'auto', LIMITS), total = Math.floor(s * 24 + 1e-6);
      expect(sum(cut)).toBe(total); expect(cut.length).toBe(Math.ceil(total / 360));
      expect(Math.min(...cut)).toBeGreaterThanOrEqual(48); expect(Math.max(...cut)).toBeLessThanOrEqual(360);
    }
  });
  it('also when there is no room to choose, and with another longest scene', () => {
    expect(cutSong(map(45), 'auto', LIMITS)).toEqual([360, 360, 360]);
    expect(cutSong(map(30.1), 'auto', LIMITS).length).toBe(3);
    const odd = cutSong(map(40), 'auto', { min: 2, max: 10.04 });
    expect(odd.length).toBe(4); expect(sum(odd)).toBe(960);
  });
  it('still cuts on a bar where it can', () => {
    let t = 0;
    for (const f of cutSong(map(40), 'auto', LIMITS).slice(0, -1)) { t += f; expect(t % 48).toBe(0); }
  });
});

describe('editing a music video', () => {
  const total = Math.floor(64.3 * 24 + 1e-6);
  it('keeps the film as long as the song whatever length a scene gets', () => {
    for (const id of ['seg-1', 'seg-3', 'seg-5']) for (const v of [0.1, 2, 4.4, 9, 14.99, 40]) {
      const m = setSongSceneSeconds(song(64.3), id, v, LIMITS);
      expect(sum(frames(m))).toBe(total); expect(frames(m).every(f => f >= 48 && f <= 360)).toBe(true); expect(fitsTrack(m)).toBe(true);
    }
    expect(frames(setSongSceneSeconds(song(64.3), 'seg-1', 10, LIMITS))[0]).toBe(240);
  });
  it('fills what no other scene can take with a new one right there', () => {
    const m = setSongSceneSeconds(song(45), 'seg-1', 5, LIMITS);
    expect(frames(m)).toEqual([120, 240, 360, 360]);
    expect(scenes(m).map(s => s.id)).toEqual(['seg-1', 'seg-4', 'seg-2', 'seg-3']);
  });
  it('leaves clips alone that keep their place in the song', () => {
    let m = song(45); for (const s of scenes(m)) m = completeItem(m, s.id, { outputId: `/${s.id}.mp4` });
    expect(scenes(setSongSceneSeconds(m, 'seg-1', 5, LIMITS)).map(s => s.state)).toEqual(['planned', 'planned', 'done', 'done']);
  });
  it('adds and removes scenes within the song, and closes what is left on request', () => {
    const more = addSongScene(song(45), 'seg-2', LIMITS)!;
    expect(frames(more)).toEqual([360, 180, 180, 360]); expect(scenes(more).map(s => s.id)).toEqual(['seg-1', 'seg-2', 'seg-4', 'seg-3']);
    expect(sum(frames(removeSongScene(more, 'seg-4', LIMITS)))).toBe(1080);
    const gone = removeSongScene(song(45), 'seg-2', LIMITS);
    expect(frames(gone)).toEqual([360, 360]); expect(trackGap(gone)).toBeCloseTo(-15); expect(fitsTrack(gone)).toBe(false);
    const again = fitSong(gone, LIMITS);
    expect(frames(again)).toEqual([360, 360, 360]); expect(fitsTrack(again)).toBe(true);
    // One second is no scene: the last two share it.
    let m = song(31); m = removeSongScene(m, scenes(m)[2].id, LIMITS); m = fitSong(setLocked(m, 'seg-1', true), LIMITS);
    expect(sum(frames(m))).toBe(744);
  });
});

describe('a film to a track of one\'s own', () => {
  it('ends with the track: at most one step of the model too long, cut off when it is joined', () => {
    for (const track of [7.3, 19, 30, 61.77, 109.4, 214.2]) {
      const n = Math.ceil(track / 15), s = Array.from({ length: n }, () => ({ continuous: false })), out = fitToTrack(s, s.map(() => 6), track, LIMITS), over = filmLength(s, out) - track;
      expect(over).toBeGreaterThanOrEqual(-1e-6); expect(over).toBeLessThan(18 / 24); expect(out.every(v => v >= 2 && v <= 15)).toBe(true);
    }
  });
  it('counts crossfades, seamless scenes and scenes that keep their length', () => {
    const s = [{ continuous: false }, { continuous: false, blend: 1 }, { continuous: true }], out = fitToTrack(s, [5, 5, 5], 24, LIMITS, [undefined, 8]);
    expect(out[1]).toBe(8); expect(filmLength(s, out) - 24).toBeGreaterThanOrEqual(-1e-6); expect(filmLength(s, out) - 24).toBeLessThan(0.75);
  });
  it('plans as few scenes as the track needs', () => {
    const m = withTrack(film(0), 61.77);
    expect(wantedFor(m)).toEqual({ seconds: 61.77 }); expect(autoScenes(m, 61.77, LIMITS)).toBe(5);
    expect(outlineRequest(m, LIMITS, 'suggest').user).toContain('Scenes: exactly 5 (as few as possible, each up to 15 s)');
    expect(wantedFor(setWanted(m, { seconds: 20 })).seconds).toBe(20);
    expect(autoScenes(film(0), 30, LIMITS)).toBe(2);
    // The user's own scenes with inputs are never dropped.
    let own = film(3); for (const s of scenes(own)) own = setSceneInputs(own, s.id, { first: { path: '/a.png', media: 'image' } });
    expect(autoScenes(own, 15, LIMITS)).toBe(3);
    const r = checkOutline({ lore: 'L', segments: Array.from({ length: 6 }, (_, n) => ({ title: `S${n}`, beat: 'x', seconds: 5, transition: 'cut' })) }, m, LIMITS, 'suggest');
    expect(r.warnings).toEqual(['The planner made 6 scenes; 5 would be enough for 61.77 s.', 'Scene lengths fitted to the music (61.77 s).']);
    expect(filmLength(r.outline!.plan.segments, r.outline!.plan.segments.map(s => s.seconds))).toBeGreaterThanOrEqual(61.77);
  });
  it('is fitted by a button, adding scenes only when it must', () => {
    const m = withTrack(film(2), 28);
    expect(fitsTrack(m)).toBe(false);
    const fit = fitMovieToTrack(m, 28, LIMITS);
    expect(scenes(fit).length).toBe(2); expect(fitsTrack(fit)).toBe(true);
    const long = fitMovieToTrack(withTrack(film(2), 50), 50, LIMITS);
    expect(scenes(long).length).toBe(4); expect(fitsTrack(long)).toBe(true);
    expect(trackGap(film(2))).toBeUndefined();
  });
  it('cuts the last clip to the end of the track', () => {
    let m = fitMovieToTrack(withTrack(setTransition(film(2), 'seg-2', 'blend', 1), 24), 24, LIMITS);
    for (const s of scenes(m)) m = completeItem(m, s.id, { outputId: `/${s.id}.mp4`, seconds: actualSeconds(m, s, false) });
    const p = assemblyPlan(m);
    if (!p.ok) throw new Error('not ready');
    expect(p.expectedSeconds).toBeCloseTo(24, 1);
  });
});
