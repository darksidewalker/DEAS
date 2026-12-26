/**
 * Movie Maker music video (UX-22d8): a film made to one song. The song is cut into scenes at its bars (rather where the sound changes,
 * never inside a sung word when there is a choice), each scene knows the words sung in it, MiniMax H3 gets exactly that part of the
 * song as an audio reference, and the finished film carries the song itself. Everything counts in whole frames of 24 fps from the
 * song's start, so scenes cannot drift away from it. Pure: no React, no IPC.
 */
import { addScene, ensureEverywhere, removeScene, reviseItem, setEverywhere, setMix, setMusicFile, setSceneSeconds, songMode, staleMovedScenes, MUSIC_TEXT_LIMITS, WANTED_LIMITS, type MovieItem, type MovieManifest } from './movieManifest.ts';

/** `native_movie_song_map`: tempo, beats and bars (`change`: how much the sound turns there, 0–1), seconds in the file. */
export interface SongMap { seconds: number; bpm: number | null; beats: number[]; bars: { at: number; change: number }[] }
/** Start, end and text of a sung word (`native_movie_song_words`). */
export type SongWord = readonly [number, number, string];
/** `marks`: times inside the line, by the number of words before them (the last one may be the line's end). */
export interface TimedLine { at: number; text: string; marks?: [number, number][] }

const FPS = 24;
const segs = (m: MovieManifest) => m.items.filter(i => i.kind === 'segment');
const musicItem = (m: MovieManifest) => m.items.find(i => i.kind === 'music');

// --- lyrics ---------------------------------------------------------------------------------------------------------------------------

const STAMP = /^\s*\[(\d{1,3}):(\d{1,2}(?:[.:]\d{1,3})?)\]/, MARK = /^<(\d{1,3}):(\d{1,2}(?:\.\d{1,3})?)>$/;
const seconds = (min: string, sec: string) => Number(min) * 60 + Number(sec.replace(':', '.'));
/** Lyrics with times, one `[mm:ss.xx] words` per line, optionally with `<mm:ss.xx>` between words (the LRC form); lines without a time are not placed. In time order. */
export function parseTimed(text: string | undefined): TimedLine[] {
  const out: TimedLine[] = [];
  for (const raw of (text ?? '').split('\n')) {
    let line = raw; const at: number[] = [], words: string[] = [], marks: [number, number][] = [];
    for (let k = STAMP.exec(line); k; k = STAMP.exec(line)) { at.push(seconds(k[1], k[2])); line = line.slice(k[0].length); }
    for (const w of line.replace(/<\d[^<>]*>/g, ' $& ').split(/\s+/).filter(Boolean)) { const k = MARK.exec(w); if (k) { if (words.length) marks.push([words.length, seconds(k[1], k[2])]); } else words.push(w); }
    // Times inside a line belong to one place only; one that runs backwards is a typing slip.
    const kept = at.length === 1 ? marks.filter(([, t], n) => t > (n ? marks[n - 1][1] : at[0])) : [];
    if (words.length) for (const t of at) out.push({ at: t, text: words.join(' '), ...(kept.length ? { marks: kept } : {}) });
  }
  return out.sort((a, b) => a.at - b.at);
}
const clock = (s: number) => { const c = Math.max(0, Math.round(s * 100)); return `${String(Math.floor(c / 6000)).padStart(2, '0')}:${String(Math.floor(c / 100) % 60).padStart(2, '0')}.${String(c % 100).padStart(2, '0')}`; };
const lineText = (l: TimedLine) => { const words = l.text.split(' '), at = new Map(l.marks); return words.map((w, n) => `${w}${at.has(n + 1) ? ` <${clock(at.get(n + 1)!)}>` : ''}`).join(' '); };
export function timedText(lines: readonly TimedLine[]): string {
  const out: string[] = []; let size = 0;
  for (const l of lines) { const text = `[${clock(l.at)}] ${lineText(l)}`; size += text.length + 1; if (size > MUSIC_TEXT_LIMITS.timed) break; out.push(text); }
  return out.join('\n');
}
/** The sung lines of plain or timed lyrics: no times, no `[Verse]` marks, no empty lines. */
export const plainLines = (text: string | undefined): string[] => (text ?? '').split('\n')
  .map(l => { while (STAMP.test(l)) l = l.replace(STAMP, ''); return l.replace(/\[[^\]]*\]|<\d[^<>]*>/g, ' ').replace(/\s+/g, ' ').trim(); }).filter(l => /[\p{L}\p{N}]/u.test(l));
/** Words as they are compared; a script without spaces is compared character by character. */
const tokens = (s: string) => s.toLowerCase().normalize('NFKD').replace(/[\u0300-\u036f'’]/g, '').match(/[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]|[\p{L}\p{N}]+/gu) ?? [];
/** 2 = the same word, 1 = heard a little differently (`lightin` / `lighting`), 0 = another word. */
function alike(a: string, b: string): number {
  if (a === b) return 2;
  if (Math.min(a.length, b.length) < 3) return 0;
  let row = Array.from({ length: b.length + 1 }, (_, k) => k);
  for (let i = 1; i <= a.length; i++) { const next = [i]; for (let k = 1; k <= b.length; k++) next.push(Math.min(next[k - 1] + 1, row[k] + 1, row[k - 1] + (a[i - 1] === b[k - 1] ? 0 : 1))); row = next; }
  return row[b.length] / Math.max(a.length, b.length) <= 0.34 ? 1 : 0;
}
/** What was heard, as lines: a new one after a pause or a sentence, at most ten words. */
export function heardLines(words: readonly SongWord[]): TimedLine[] {
  const lines: SongWord[][] = []; let last: SongWord | undefined;
  for (const w of words) {
    if (!last || w[0] - last[1] > 0.45 || lines[lines.length - 1].length >= 10 || /[.!?]$/.test(last[2])) lines.push([w]);
    // `green` + `-haired`, `mid` + `-air`: one word.
    else if (/^[-'’]/.test(w[2])) { const line = lines[lines.length - 1], x = line.pop()!; line.push([x[0], w[1], `${x[2]}${w[2]}`]); }
    else lines[lines.length - 1].push(w);
    last = w;
  }
  return lines.map(l => withMarks({ at: l[0][0], text: l.map(w => w[2]).join(' ') }, l.map((w, n) => [n, w[0]]), l[l.length - 1][1]));
}
/** A line with a time every few words and at its end; more would only make the text hard to read. */
function withMarks(line: TimedLine, starts: readonly [number, number][], end?: number): TimedLine {
  const marks: [number, number][] = []; let word = 0, time = line.at;
  const total = line.text.split(' ').length;
  for (const [n, at] of starts) if (n - word >= 3 && total - n >= 2 && at > time) { marks.push([n, at]); word = n; time = at; }
  if (end !== undefined && end > time) marks.push([total, end]);
  return marks.length ? { ...line, marks: marks.map(([n, at]) => [n, Math.round(at * 100) / 100]) } : line;
}
/**
 * Lyrics with times. With `known` lyrics their own words are kept and only placed by what was heard (names are often heard wrong); a line
 * nothing was heard of goes between its neighbours, and singing the known lyrics leave out (a repeated line) is added as heard. Known
 * lyrics that do not fit the song (under a third recognised) are not used.
 */
export function alignLyrics(words: readonly SongWord[], known?: string): { lines: TimedLine[]; matched: boolean } {
  const lines = plainLines(known);
  const want = lines.flatMap((l, line) => l.split(' ').flatMap((w, word) => tokens(w).map((t, k) => ({ t, line, word, first: k === 0 }))));
  const heard = words.flatMap((w, word) => { const parts = tokens(w[2]); return parts.map((t, k) => ({ t, word, at: w[0] + (w[1] - w[0]) * k / parts.length, end: w[0] + (w[1] - w[0]) * (k + 1) / parts.length })); });
  if (!want.length || !heard.length || want.length * heard.length > 9_000_000) return { lines: heardLines(words), matched: false };
  const cols = heard.length + 1, best = new Uint16Array((want.length + 1) * cols);
  for (let i = want.length - 1; i >= 0; i--) for (let k = heard.length - 1; k >= 0; k--) {
    const same = alike(want[i].t, heard[k].t);
    best[i * cols + k] = Math.max(best[(i + 1) * cols + k], best[i * cols + k + 1], same ? same + best[(i + 1) * cols + k + 1] : 0);
  }
  const found: { i: number; k: number }[] = [];
  for (let i = 0, k = 0; i < want.length && k < heard.length;) {
    const same = alike(want[i].t, heard[k].t), here = best[i * cols + k];
    if (same && here === same + best[(i + 1) * cols + k + 1]) { found.push({ i, k }); i++; k++; }
    else if (here === best[i * cols + k + 1]) k++;
    else i++;
  }
  if (found.length < want.length / 3) return { lines: heardLines(words), matched: false };
  const placed = lines.map((text, line) => {
    const mine = found.filter(f => want[f.i].line === line);
    if (!mine.length) return { text, at: undefined, end: undefined, starts: [] as [number, number][] };
    const start = want.findIndex(w => w.line === line), head = mine[0], tail = mine[mine.length - 1];
    const after = want.filter((w, n) => w.line === line && n > tail.i).length;
    // The words before the first and after the last recognised one still take their time.
    return { text, at: Math.max(0, heard[head.k].at - 0.3 * (head.i - start)), end: heard[tail.k].end + 0.3 * after, starts: mine.filter(f => want[f.i].first).map((f): [number, number] => [want[f.i].word, heard[f.k].at]) };
  });
  const at = placed.map(p => p.at);
  for (let n = 0; n < at.length; n++) {
    if (at[n] !== undefined) { if (n && at[n]! < at[n - 1]!) at[n] = at[n - 1]!; continue; }
    let next = n; while (next < at.length && at[next] === undefined) next++;
    const from = n ? at[n - 1]! : Math.max(0, (at[next] ?? 0) - 2 * (next + 1)), to = at[next] ?? from + 2 * (next - n + 1);
    at[n] = from + Math.max(0, to - from) / (next - n + 1);
  }
  const out = placed.map((p, n) => withMarks({ at: Math.round(at[n]! * 100) / 100, text: p.text }, p.starts, p.end === undefined ? undefined : Math.min(p.end, at[n + 1] ?? Infinity)));
  // Heard between two known lines (or after the last) where neither is sung: at least three words in a row.
  const used = new Set(found.map(f => heard[f.k].word)), quiet = (w: SongWord) => placed.every((p, n) => w[1] < at[n]! - 0.2 || w[0] > (p.end ?? at[n]!) + 0.3);
  const runs: SongWord[][] = [[]];
  words.forEach((w, n) => { if (!used.has(n) && quiet(w)) runs[runs.length - 1].push(w); else if (runs[runs.length - 1].length) runs.push([]); });
  const extra = runs.filter(r => r.length >= 3).flatMap(heardLines);
  return { lines: [...out, ...extra].sort((a, b) => a.at - b.at), matched: true };
}
/** Every word with its time: known times are kept, the words between two of them share the space (at most 0.6 s each where no end is known). */
function spread(lines: readonly TimedLine[]): { at: number; end: number; word: string; line: number }[] {
  return lines.flatMap((l, line) => {
    const parts = l.text.split(' '), next = lines[line + 1]?.at ?? Infinity;
    const known: [number, number][] = [[0, l.at], ...(l.marks ?? []).filter(([n]) => n <= parts.length)], last = known[known.length - 1];
    if (last[0] < parts.length) { const left = parts.length - last[0]; known.push([parts.length, last[1] + Math.min(0.6 * left, Math.max(0.05 * left, next - last[1]))]); }
    return known.slice(1).flatMap(([n, to], k) => { const [from, start] = known[k], each = (to - start) / (n - from); return parts.slice(from, n).map((word, i) => ({ at: start + i * each, end: start + (i + 1) * each, word, line })); });
  });
}
/** The words sung between two times, line by line (` / ` between lines); a word belongs where most of it is heard. */
export function wordsBetween(lines: readonly TimedLine[], from: number, to: number): string {
  let line = -1, out = '';
  for (const w of spread(lines)) { const mid = (w.at + w.end) / 2; if (mid < from || mid >= to) continue; out += `${!out ? '' : w.line === line ? ' ' : ' / '}${w.word}`; line = w.line; }
  return out;
}

// --- cutting the song into scenes -------------------------------------------------------------------------------------------------------

/** Usual scene lengths to choose from, seconds; `auto` = as few scenes as the song needs, each as long as the model takes. */
export const SONG_PACES = { auto: 'auto', fast: 4, medium: 7, slow: 11 } as const;
export type SongPace = keyof typeof SONG_PACES;
/**
 * Scene lengths in whole frames that together are the song. Cuts go to bars (beats where bars are too far apart, any frame without a
 * pulse): near the wanted length, rather where the sound changes or a line begins, not inside a line if it can be helped.
 */
export function cutSong(map: SongMap, wanted: number | 'auto', limits: { min: number; max: number }, lines: readonly TimedLine[] = [], maxScenes: number = WANTED_LIMITS.scenes): number[] {
  const total = Math.floor(map.seconds * FPS + 1e-6), min = Math.ceil(limits.min * FPS), max = Math.floor(limits.max * FPS);
  if (total < min || total > max * maxScenes) return [];
  const auto = wanted === 'auto', few = Math.ceil(total / max);
  const goal = auto ? total / few : Math.min(max, Math.max(min, wanted * FPS, total / maxScenes * 1.15));
  const sung = spread(lines);
  const inLine = (f: number) => { const t = f / FPS, w = sung.find(x => t > x.at + 0.08 && t < x.end - 0.02); if (w) return 2; const k = sung.findIndex(x => x.at >= t - 0.08); return k > 0 && sung[k].line === sung[k - 1].line ? 1 : 0; };
  // Cost of a cut at a frame; the end of the song costs nothing.
  const points = new Map<number, number>();
  const put = (seconds: number, cost: number) => { const f = Math.round(seconds * FPS); if (f >= min && f <= total - min) points.set(f, Math.min(points.get(f) ?? Infinity, cost + inLine(f))); };
  for (const b of map.bars) put(b.at, -0.9 * b.change);
  for (const b of map.beats) put(b, 0.8);
  // Always a way through, also where the song has no pulse.
  const free = (f: number) => { if (f >= min && f <= total - min && !points.has(f)) points.set(f, (map.bars.length ? 4 : 0) + inLine(f)); };
  for (let f = min; f <= total - min; f += 6) free(f);
  // The fewest scenes can leave no room at all: every one is then as long as it gets, counted from either end.
  for (let k = 1; auto && k < few; k++) { free(k * max); free(total - k * max); }
  points.set(total, 0);
  const at = [0, ...[...points.keys()].sort((a, b) => a - b)];
  // Cheapest way through the song; when that takes too many scenes, each cut is made dearer until it does not.
  for (const each of auto ? [1e5] : [0.3, 1, 3, 10, 1000]) {
    const cost = at.map(() => Infinity), from = at.map(() => -1);
    cost[0] = 0;
    for (let k = 1; k < at.length; k++) for (let i = k - 1; i >= 0 && at[k] - at[i] <= max; i--) {
      if (at[k] - at[i] < min || cost[i] === Infinity) continue;
      const off = Math.log((at[k] - at[i]) / goal), sum = cost[i] + points.get(at[k])! + 3 * off * off * (off > 0 ? 1.4 : 1) + each;
      if (sum < cost[k]) { cost[k] = sum; from[k] = i; }
    }
    const out: number[] = [];
    for (let k = at.length - 1; from[k] >= 0; k = from[k]) out.unshift(at[k] - at[from[k]]);
    if (out.length <= maxScenes) return out;
  }
  return [];
}

// --- the movie --------------------------------------------------------------------------------------------------------------------------

/** Where a scene plays in the song, in seconds. */
export function songSpan(m: MovieManifest, id: string): { from: number; to: number } | undefined {
  let t = 0;
  for (const s of segs(m)) { const to = t + (s.seconds ?? 0); if (s.id === id) return { from: Math.round(t * FPS) / FPS, to: Math.round(to * FPS) / FPS }; t = to; }
  return undefined;
}
/** The words sung in a scene, `''` when none are; `undefined` when the song's words are not known. */
export function sungIn(m: MovieManifest, id: string): string | undefined {
  const lines = parseTimed(musicItem(m)?.timed), span = songSpan(m, id);
  return lines.length && span ? wordsBetween(lines, span.from, span.to) : undefined;
}
/** The lines sung in a scene with their times in it, from its first frame; empty when none are known. A line that goes on from the scene before starts at 0. */
export function sungLines(m: MovieManifest, id: string): { from: number; to: number; text: string }[] {
  const lines = parseTimed(musicItem(m)?.timed), span = songSpan(m, id), out: { from: number; to: number; text: string; line: number }[] = [];
  if (!span) return [];
  for (const w of spread(lines)) {
    const mid = (w.at + w.end) / 2, last = out[out.length - 1];
    if (mid < span.from || mid >= span.to) continue;
    const from = Math.max(0, w.at - span.from), to = Math.min(span.to, w.end) - span.from;
    if (last?.line === w.line) { last.text += ` ${w.word}`; last.to = to; } else out.push({ from, to, text: w.word, line: w.line });
  }
  return out.map(({ from, to, text }) => ({ from: Math.round(from * 10) / 10, to: Math.round(to * 10) / 10, text }));
}
/** Whether somebody sings on camera in this scene: only then H3 gets the song. A scene without words has no singing. */
export const singsIn = (m: MovieManifest, scene: MovieItem): boolean => songMode(m) && scene.sings !== false && sungIn(m, scene.id) !== '';
export type SongRefusal = 'locked' | 'short';
/**
 * Makes the movie a music video of its track: one scene per cut, all hard cuts, and the song as the film's sound. Scenes that exist keep
 * their text and pictures, in order, and get the new lengths; what is left over goes. Without a picture kept in every scene the first
 * picture of the pool becomes that, because H3 takes a sound only together with a picture.
 */
export function applySongCut(m: MovieManifest, frames: readonly number[]): { movie: MovieManifest } | { refused: SongRefusal } {
  const file = musicItem(m)?.file;
  if (!file || !frames.length) return { refused: 'short' };
  if (segs(m).some(s => s.locked)) return { refused: 'locked' };
  let next = m;
  for (const s of segs(m).slice(frames.length).reverse()) next = removeScene(next, s.id);
  while (segs(next).length < frames.length) next = addScene(next, 5);
  segs(next).forEach((s, n) => { next = reviseItem(next, s.id, { seconds: frames[n] / FPS, continuous: false, blend: undefined }); });
  const total = Math.round(frames.reduce((a, f) => a + f, 0) / FPS * 1000) / 1000;
  next = setMix(setMusicFile({ ...next, targetSeconds: total }, file), { mode: 'song' });
  const pool = next.media ?? [];
  const singer = pool.some(x => x.everywhere && x.media === 'image') ? undefined : pool.find(x => x.media === 'image' && (x.role ?? 'reference') === 'reference');
  return { movie: singer ? setEverywhere(next, singer.path, true).movie : ensureEverywhere(next).movie };
}
/** Shares `diff` frames out along `order` (less when negative), each scene within the limits; what is left cannot be placed. */
function share(frames: number[], order: readonly number[], diff: number, min: number, max: number): number {
  for (const k of order) { const take = diff > 0 ? Math.min(diff, Math.max(0, max - frames[k])) : Math.max(diff, Math.min(0, min - frames[k])); frames[k] += take; diff -= take; if (!diff) break; }
  return diff;
}
const frameList = (m: MovieManifest) => segs(m).map(s => Math.round((s.seconds ?? 0) * FPS));
/** The frames the scenes of a music video have to fill. */
const songFrames = (m: MovieManifest) => { const t = musicItem(m)?.fileSeconds; return t ? Math.floor(t * FPS + 1e-6) : frameList(m).reduce((a, f) => a + f, 0); };
/** Puts new lengths on the scenes; `add`: a new scene behind scene `after`. Scenes that end up where they were stay as they are. */
function withFrames(m: MovieManifest, frames: readonly number[], add?: { after: number; frames: number }): MovieManifest {
  let next = m; const ids = segs(m).map(s => s.id);
  if (add) next = addScene(next, add.frames / FPS, ids[add.after]);
  ids.forEach((id, n) => { if (Math.round((segs(m)[n].seconds ?? 0) * FPS) !== frames[n]) next = setSceneSeconds(next, id, frames[n] / FPS, m); });
  return next;
}
/**
 * A new length for one scene of a music video. The film still ends with the song: the scenes after it (then those before it) take what it
 * gives or needs, and when they are as long as they can be a new scene fills the rest. Locked scenes keep their length.
 */
export function setSongSceneSeconds(m: MovieManifest, id: string, wanted: number, limits: { min: number; max: number }): MovieManifest {
  const all = segs(m), at = all.findIndex(s => s.id === id), min = Math.ceil(limits.min * FPS), max = Math.floor(limits.max * FPS);
  if (at < 0 || !Number.isFinite(wanted) || all[at].locked) return m;
  const frames = frameList(m), order = [...all.keys()].filter(k => k > at).concat([...all.keys()].filter(k => k < at).reverse()).filter(k => !all[k].locked);
  frames[at] = Math.min(max, Math.max(min, Math.round(wanted * FPS)));
  const left = share(frames, order, songFrames(m) - frames.reduce((a, f) => a + f, 0), min, max);
  if (left < 0) { frames[at] = Math.max(min, frames[at] + left); return withFrames(m, frames); }
  if (!left) return withFrames(m, frames);
  // Too short for a scene of its own: a neighbour gives what is missing.
  const own = Math.min(max, Math.max(min, left));
  if (all.length >= WANTED_LIMITS.scenes || (own > left && share(frames, [...order, at], left - own, min, max))) return m;
  return withFrames(m, frames, { after: at, frames: own });
}
/** A new scene in a music video takes half of the scene it follows (else of the longest one), so the film keeps its length. */
export function addSongScene(m: MovieManifest, afterId: string | undefined, limits: { min: number; max: number }): MovieManifest | undefined {
  const all = segs(m), frames = frameList(m), min = Math.ceil(limits.min * FPS), fits = (n: number) => n >= 0 && !all[n].locked && frames[n] >= 2 * min;
  const wanted = all.findIndex(s => s.id === afterId), longest = frames.reduce((best, f, n) => fits(n) && (best < 0 || f > frames[best]) ? n : best, -1), at = fits(wanted) ? wanted : longest;
  if (at < 0 || all.length >= WANTED_LIMITS.scenes) return undefined;
  const half = Math.floor(frames[at] / 2);
  frames[at] -= half;
  return withFrames(m, frames, { after: at, frames: half });
}
/** Removes a scene of a music video; its neighbours take its time as far as they can. */
export function removeSongScene(m: MovieManifest, id: string, limits: { min: number; max: number }): MovieManifest {
  const at = segs(m).findIndex(s => s.id === id), next = removeScene(m, id), all = segs(next);
  if (at < 0 || !all.length) return next;
  const frames = frameList(next), keys = [...all.keys()].filter(k => !all[k].locked);
  share(frames, [...keys.filter(k => k >= at), ...keys.filter(k => k < at).reverse()], songFrames(m) - frames.reduce((a, f) => a + f, 0), Math.ceil(limits.min * FPS), Math.floor(limits.max * FPS));
  return staleMovedScenes(m, withFrames(next, frames));
}
/** The scenes of a music video fitted to its song again: the last ones first, with new scenes at the end when they are not enough. */
export function fitSong(m: MovieManifest, limits: { min: number; max: number }): MovieManifest {
  const all = segs(m), min = Math.ceil(limits.min * FPS), max = Math.floor(limits.max * FPS), total = songFrames(m);
  const frames = frameList(m), keys = [...all.keys()].filter(k => !all[k].locked).reverse();
  let left = share(frames, keys, total - frames.reduce((a, f) => a + f, 0), min, max);
  let next = m; const extra: number[] = [];
  while (left > 0 && all.length + extra.length < WANTED_LIMITS.scenes) { const f = Math.min(max, left); extra.push(f); left -= f; }
  const short = extra.length ? min - extra[extra.length - 1] : 0;
  if (short > 0) { const from = extra.length > 1 ? extra.length - 2 : -1; if (from >= 0) extra[from] -= short; else share(frames, keys, -short, min, max); extra[extra.length - 1] = min; }
  next = withFrames(next, frames);
  for (const f of extra) next = addScene(next, f / FPS);
  return staleMovedScenes(m, next);
}
export { songMode };
