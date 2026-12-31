/**
 * Movie Maker planning in steps: instead of one request that has to hold the whole film, the planner is asked several small questions —
 * an outline (story bible, visual style, cast sheet, one short beat and a deliberate transition per scene), then every scene on its own
 * (its full prompt, entry/exit and dialogue, up to MiniMax H3's prompt length) knowing the story so far, how the previous scene was
 * written and ends, how it is joined to its neighbours (seamless / cut / blend) and what comes next, then a continuity review that has
 * scenes with real breaks rewritten, then the music. Each request only carries what that step needs and is sized for the chosen
 * context window, so the film's total text is no longer bounded by one request. Nothing here sends anything; `movieStoryRun.ts` does.
 */
import { plannerIdentities, plannerMediaOwner } from './movieStory.ts';
import { plainLines, singsIn, sungIn } from './movieSong.ts';
import { addScene, familyAt, ownTrackSeconds, sceneFamily, setSceneSeconds, songMode, MOVIE_LIMITS, WANTED_LIMITS, mediaRoleText, type MovieItem, type MovieManifest, type SceneFamily, type SegmentLimits } from './movieManifest.ts';
import { fitPlan, checkPlan, extractJson, fileName, goneMedia, mediumAt, musicSchema, musicInstructions, promptLimit, refmodWord, sceneActualSeconds, type PlanCheck, type PlanMode, type PlannedInput, type PlannedSegment, type StoryPlan } from './movieStory.ts';

/** Context windows the planner can ask for (the native side accepts exactly these). */
export const CONTEXT_CHOICES = [4096, 8192, 16384, 32768] as const;
export type PlannerContext = typeof CONTEXT_CHOICES[number];
export const DEFAULT_CONTEXT: PlannerContext = 8192;
/**
 * How much of a window a text takes, in the units `inputChars` counts: three of them are one token. English runs about 4 characters a
 * token, so a character counts once and leaves room; Chinese, Japanese and Korean run about one token a character and count three times.
 */
const WIDE = /[\u1100-\u11ff\u2e80-\u9fff\ua960-\ua97f\uac00-\ud7ff\uf900-\ufaff\uff00-\uffef]/g;
export const textSize = (s: string) => s.length + 2 * (s.match(WIDE)?.length ?? 0);
/** `clip` by that size. */
function clipSize(s: string, room: number): string {
  if (textSize(s) <= room) return s;
  let n = 0, used = 1;
  while (n < s.length && (used += textSize(s[n])) <= room) n++;
  return `${s.slice(0, n).trimEnd()}…`;
}
const MARGIN = 256;
/** The answer budget of a step: half the window at most, never more than the native 4095 cap. */
export const answerTokens = (context: number, wanted: number) => Math.max(256, Math.min(4095, wanted, Math.floor(context / 2)));
/** The size (`textSize`) of request text that fits beside an answer of `answer` tokens. */
export const inputChars = (context: number, answer: number) => Math.max(0, (context - answer - MARGIN) * 3);

export interface CastEntry { name: string; look: string }
/** The approved outline: the plan with one short beat per scene as its prompt, the visual style every scene shares and the cast sheet. */
export interface Outline { plan: StoryPlan; cast: CastEntry[]; style?: string }
export interface OutlineCheck { outline?: Outline; errors: string[]; warnings: string[] }
/** What one scene step returns: the scene's full text. */
export interface WrittenScene { activeCast?: string[]; prompt: string; entry?: string; exit?: string; dialogue: PlannedSegment['dialogue'] }
export interface SceneCheck { scene?: WrittenScene; errors: string[] }
/** How the film goes into a scene: the first scene has none. */
export type Transition = 'first' | 'seamless' | 'cut' | 'blend';

const NOTE_CHARS = 300;
const BEAT_CHARS = 300;
const STYLE_CHARS = 300;
const clip = (s: string, n: number) => s.length > n ? `${s.slice(0, Math.max(0, n - 1)).trimEnd()}…` : s;
const clean = (s: string) => s.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, '').trim();
const segs = (m: MovieManifest) => m.items.filter(i => i.kind === 'segment');
const mediaWord = (k: string) => k === 'image' ? 'picture' : k === 'video' ? 'clip' : 'sound';
/** The transition into planned scene `n` (seamless / blend / cut; the first scene has none). */
export const transitionOf = (s: Pick<PlannedSegment, 'continuous' | 'blend'> | undefined, n: number): Transition => n === 0 || !s ? 'first' : s.continuous ? 'seamless' : s.blend ? 'blend' : 'cut';
const itemTransition = (i: MovieItem | undefined, n: number): Transition => n === 0 || !i ? 'first' : i.continuous ? 'seamless' : i.blend ? 'blend' : 'cut';
const TRANSITION_WORD: Record<Transition, string> = { first: 'opening', seamless: 'seamless (the same take continues, no cut)', cut: 'hard cut', blend: 'crossfade' };

/** What every scene step must keep in mind so the scenes form one film. */
const CONTINUITY_RULES = [
  'The film is one ongoing cinematic story, not a set of separate clips. This scene must follow plausibly from what has happened so far and lead into what comes next: cause and effect, the same people with the same looks and clothes, the same objects and places, consistent time of day, weather, light and screen direction, unless the story itself changes them. Do not restart the story, do not re-introduce people the audience already knows, and do not resolve what later scenes still need.',
  'Write each person\'s look exactly as the cast sheet gives it whenever they are visible, and keep the visual style.',
].join(' ');
/** What the transition into this scene means for how it starts. */
const TRANSITION_IN: Record<Transition, string> = {
  first: 'This is the opening shot: establish the place, the time, the light and the people the story starts with.',
  seamless: 'The transition into this scene is SEAMLESS: MiniMax H3 extends the previous clip, so this scene starts on exactly the frame the previous scene ends on — the same place, the same people in the same positions and clothes, the same light and the same camera, with no time jump and no new setup. Describe only what happens next and how the camera keeps moving. "entry" repeats how the previous scene ended.',
  cut: 'The transition into this scene is a HARD CUT: a new camera setup (another angle, framing or a moment later). Keep everything the audience already knows consistent; make clear in the first sentence where we are and who is there, and let the action continue from what happened before.',
  blend: 'The transition into this scene is a CROSSFADE: the picture and sound dissolve from the previous scene, which usually means a passage of time, a change of place or a memory. Open on a composition that dissolves well from how the previous scene ends (similar framing, colour or light), and make the time or place change clear.',
};
/** What the transition out of this scene means for how it ends. */
const TRANSITION_OUT: Record<Exclude<Transition, 'first'>, string> = {
  seamless: 'The next scene continues this shot SEAMLESSLY: end on a stable, clearly described state (who is where, doing what, the light and the camera) that the next scene can continue from, and put it in "exit".',
  cut: 'The next scene follows after a HARD CUT: end on a clear story beat that leads into it.',
  blend: 'The next scene follows with a CROSSFADE: end on a calm composition that can dissolve into it.',
};

// --- what the film should be: length and number of scenes ---------------------------------------------------------------------------

/** The length and scene count a suggested plan aims for: what the user set, else the length of the user's own track, else the scenes' current total (30 s for none), scenes automatic. */
export function wantedFor(m: MovieManifest): { seconds: number; scenes?: number } {
  const sum = Math.round(segs(m).reduce((a, i) => a + (i.seconds ?? 0), 0) * 1000) / 1000;
  return { seconds: m.wanted?.seconds ?? (songMode(m) ? undefined : ownTrackSeconds(m)) ?? (sum > 0 ? sum : 30), ...(m.wanted?.scenes ? { scenes: m.wanted.scenes } : {}) };
}
/** *Auto*: the fewest scenes that make the length (each as long as the model takes). Scenes that keep their length or hold the user's inputs count too. */
export function autoScenes(m: MovieManifest, seconds: number, limits: SegmentLimits): number {
  const old = segs(m), set = old.filter(i => i.locked || i.state === 'done'), rest = seconds - set.reduce((a, i) => a + (i.seconds ?? 0), 0);
  return Math.min(WANTED_LIMITS.scenes, Math.max(1, set.length + Math.max(old.filter(i => !set.includes(i) && i.inputs).length, Math.ceil(Math.max(0, rest) / limits.max - 1e-6))));
}
type Timed = Pick<PlannedSegment, 'continuous' | 'blend'> & { family?: SceneFamily };
/** Length of a film of these scenes as the models really make them, less its crossfades. */
export const filmLength = (scenes: readonly Timed[], seconds: readonly number[]): number =>
  scenes.reduce((a, s, n) => a + sceneActualSeconds({ seconds: seconds[n], family: s.family }, n > 0 && !!s.continuous) - (n > 0 && !s.continuous ? s.blend ?? 0 : 0), 0);
/** How much longer than its track a film may come out of the scenes: that much is cut off the last one when they are joined. */
export const TRACK_OVER = 1;
/**
 * Scene lengths for a film to a track: the shortest film that is not shorter than the track, from the lengths the planner gave (the model
 * makes whole steps only; what is too much is cut off the last scene when the film is joined). Fixed scenes keep their length.
 */
export function fitToTrack(scenes: readonly Timed[], given: readonly number[], track: number, limits: SegmentLimits, fixed: readonly (number | undefined)[] = []): number[] {
  const step = limits.step ?? 0.1, round = (v: number) => Math.round(v * 1000) / 1000;
  const lost = scenes.reduce((a, s, n) => a + (n > 0 && !s.continuous ? s.blend ?? 0 : 0), 0);
  let out = fitLengths(given, track + lost, limits, fixed);
  const length = (x: readonly number[]) => filmLength(scenes, x);
  const moved = (by: number) => out.flatMap((v, n) => fixed[n] !== undefined || v + by < limits.min - 1e-9 || v + by > limits.max + 1e-9 ? [] : [out.map((x, k) => k === n ? round(x + by) : x)]);
  for (let turn = 0; turn < 2000 && length(out) < track - 1e-6; turn++) {
    const next = moved(step).sort((a, b) => length(b) - length(a) || Math.max(...a) - Math.max(...b))[0];
    if (!next) break;
    out = next;
  }
  // Shorter again wherever the film still reaches the end of the track; a step may change nothing yet, so larger ones are tried too.
  for (let turn = 0; turn < 2000; turn++) {
    const now = length(out), next = [1, 2, 3].flatMap(k => moved(-k * step)).filter(x => length(x) >= track - 1e-6 && length(x) < now - 1e-6).sort((a, b) => length(a) - length(b))[0];
    if (!next) break;
    out = next;
  }
  return out;
}
/**
 * The movie with its scenes fitted to the length of its track: lengths are shared out in proportion, empty scenes are added at the end only
 * when the existing ones cannot be long enough. Made and locked scenes keep their length.
 */
export function fitMovieToTrack(m: MovieManifest, track: number, limits: SegmentLimits): MovieManifest {
  const set = (x: MovieManifest) => segs(x).map(i => i.locked || i.state === 'done' ? i.seconds : undefined);
  const timed = (x: MovieManifest) => segs(x).map((i, n): Timed => ({ continuous: !!i.continuous && n > 0, ...(i.blend ? { blend: i.blend } : {}), family: sceneFamily(x, i) }));
  let next = m;
  while (segs(next).length < WANTED_LIMITS.scenes && filmLength(timed(next), segs(next).map((_, n) => set(next)[n] ?? limits.max)) < track - 1e-6) next = addScene(next, limits.min);
  const seconds = fitToTrack(timed(next), segs(next).map(i => i.seconds ?? limits.min), track, limits, set(next));
  segs(next).forEach((s, n) => { if (s.seconds !== seconds[n]) next = setSceneSeconds(next, s.id, seconds[n], m); });
  return next;
}
/** How far a film to the user's own track is from the track's end: positive = too long. `undefined` when it does not have to fit. */
export function trackGap(m: MovieManifest): number | undefined {
  const track = songMode(m) ? m.items.find(i => i.kind === 'music')?.fileSeconds : ownTrackSeconds(m), scenes = segs(m);
  if (!track || !scenes.length) return undefined;
  if (songMode(m)) { const gap = Math.round(scenes.reduce((a, i) => a + (i.seconds ?? 0), 0) * 24) - Math.floor(track * 24 + 1e-6); return gap / 24; }
  return filmLength(scenes.map((i, n) => ({ continuous: !!i.continuous && n > 0, ...(i.blend ? { blend: i.blend } : {}), family: sceneFamily(m, i) })), scenes.map(i => i.seconds ?? 0)) - track;
}
/** Whether scenes and track end together (the last frames too much are cut off when the film is joined). */
export const fitsTrack = (m: MovieManifest): boolean => { const gap = trackGap(m); return gap === undefined || (songMode(m) ? Math.abs(gap) < 1e-6 : gap > -1e-3 && gap <= TRACK_OVER); };
/** Why a length/count cannot be planned with this model's scene limits (each scene min–max s, at most 60 scenes), or undefined. */
export function wantedFit(w: { seconds: number; scenes?: number }, limits: SegmentLimits): { why: 'short' | 'long' | 'fewScenes' | 'manyScenes'; min: number; max: number } | undefined {
  const lo = (w.scenes ?? 1) * limits.min, hi = (w.scenes ?? 60) * limits.max;
  if (w.seconds < lo - 1e-9) return { why: w.scenes ? 'manyScenes' : 'short', min: lo, max: hi };
  if (w.seconds > hi + 1e-9) return { why: w.scenes ? 'fewScenes' : 'long', min: lo, max: hi };
  return undefined;
}
/** The message key for each reason a length/count cannot be planned. */
export const WANTED_FIT_KEYS = { short: 'wizards.movie.plan.fit.short', long: 'wizards.movie.plan.fit.long', fewScenes: 'wizards.movie.plan.fit.fewScenes', manyScenes: 'wizards.movie.plan.fit.manyScenes' } as const;
/**
 * Scene lengths brought as close to `total` as the grid allows: each scene stays within min–max on the step grid, fixed scenes (made or
 * locked ones that keep their length) are not changed, and the others are scaled in proportion to what the planner gave.
 */
export function fitLengths(seconds: readonly number[], total: number, limits: SegmentLimits, fixed: readonly (number | undefined)[] = []): number[] {
  const step = limits.step ?? 0.1, uMin = Math.ceil(limits.min / step - 1e-9), uMax = Math.floor(limits.max / step + 1e-9);
  const units = seconds.map((v, n) => fixed[n] !== undefined ? Math.round(fixed[n]! / step) : Math.min(uMax, Math.max(uMin, Math.round(v / step))));
  const free = seconds.map((_, n) => fixed[n] === undefined);
  const fixedUnits = units.reduce((a, u, n) => a + (free[n] ? 0 : u), 0);
  const freeCount = free.filter(Boolean).length;
  if (!freeCount) return units.map(u => Math.round(u * step * 1000) / 1000);
  const want = Math.min(freeCount * uMax, Math.max(freeCount * uMin, Math.round(total / step) - fixedUnits));
  const given = seconds.reduce((a, v, n) => a + (free[n] ? Math.max(v, step) : 0), 0);
  const target = seconds.map((v, n) => free[n] ? Math.max(v, step) * want / given : 0);
  for (let n = 0; n < units.length; n++) if (free[n]) units[n] = Math.min(uMax, Math.max(uMin, Math.round(target[n])));
  let diff = want - units.reduce((a, u, n) => a + (free[n] ? u : 0), 0);
  while (diff !== 0) {
    let best = -1, gap = -Infinity;
    for (let n = 0; n < units.length; n++) {
      if (!free[n] || (diff > 0 ? units[n] >= uMax : units[n] <= uMin)) continue;
      const g = diff > 0 ? target[n] - units[n] : units[n] - target[n];
      if (g > gap) { gap = g; best = n; }
    }
    if (best < 0) break;
    units[best] += diff > 0 ? 1 : -1; diff += diff > 0 ? -1 : 1;
  }
  return units.map(u => Math.round(u * step * 1000) / 1000);
}

// --- music video --------------------------------------------------------------------------------------------------------------------------

/** What every planner step is told when the film is a music video. */
const SONG_RULES = 'This film is a MUSIC VIDEO of an existing song: the scenes are cut to the song and their lengths are fixed. What is seen in a scene fits the words sung in it: show what they say, feel or stand for, in one visual idea that runs through the whole film and comes back stronger in every chorus. The singer sings on camera, except in scenes marked "nobody sings". The sound is the song alone: never write spoken dialogue, other music or sound effects, and never change, add or translate sung words.';
/** The lyrics name other people and looks; without this the planner dresses the singer after them. */
const SINGER_RULE = 'The singer is the person in the user\'s picture (or saved reference): face, hair, clothing and other features exactly as described there, in every scene. The lyrics never change that: a name, hair colour or dress they mention is not the singer\'s, but an image or another person.';
const LOOK_RULE = 'Whoever or whatever a listed picture shows looks exactly as its description says: its "cast" entry repeats that look, and nothing in the story changes it.';
/** Whether the planner knows somebody by sight: a described picture or clip, or a RefMod that is not only sound. */
const seesSomeone = (m: MovieManifest) => !!m.media?.some(x => x.media !== 'audio' && x.note?.trim()) || !!m.refmods?.some(r => !r.kinds?.length || r.kinds.some(k => k !== 'audio'));
/** The song's part in a scene, for the planner; `''` when the film is no music video. */
function songNote(m: MovieManifest, scene: MovieItem | undefined): string {
  if (!scene || !songMode(m)) return '';
  const words = sungIn(m, scene.id);
  return `${words ? `sung here: "${words}"` : words === '' ? 'no words are sung here (instrumental part)' : 'sung words not known'}${singsIn(m, scene) ? '' : ' — nobody sings on camera'}`;
}

// --- step 1: the outline ----------------------------------------------------------------------------------------------------------

/** The outline request: the idea, short media notes and (writing) the user's scenes in short; the answer holds only short beats. */
export function outlineRequest(m: MovieManifest, limits: SegmentLimits, mode: PlanMode): { system: string; user: string; chars: number; size: number } {
  const brief = m.items.find(i => i.id === 'brief');
  const scenes = segs(m), pool = m.media ?? [];
  const sceneSchema = mode === 'write'
    ? '{"title": string, "beat": string}'
    : '{"title": string, "beat": string, "seconds": number, "transition": "cut" | "seamless" | "blend", "inputs"?: [{"media": string, "role": "reference" | "first" | "last"}]}';
  const identities = plannerIdentities(m);
  const system = [
    'You are a film planner. This is the first of several steps: plan the structure of the film only. Every scene is written out in full later, one at a time, so keep this answer short. Answer with one JSON object only, no prose and no code fence.',
    `Schema: {"lore": string, "style": string, "cast": [{"name": string, "look": string}], "segments": [${sceneSchema}]}.`,
    '"lore" is the story bible in at most 250 words: setting, era, tone, chronology. "style" is the one visual style of the whole film in at most 30 words (look, lens, colour, light, era); every scene uses it. "cast" names every recurring person, creature or place once; its "look" is the fixed appearance used in every scene (face, hair, clothing, colours; for a place its look and light) in at most 40 words.',
    'The segments are the shots of one ongoing cinematic story with a beginning, a middle and an end: every beat follows from the one before (cause and effect), the same people and places carry through, time moves forward plausibly, and the last scene resolves the story. Each segment is one scene/shot; "beat" says in one or two sentences (at most 40 words) what happens and who is in it, using the cast names.',
    ...(songMode(m) ? [`${SONG_RULES} A music video needs no plot; the scenes may move between places and images as the song does.${seesSomeone(m) ? ` ${SINGER_RULE}` : ''}`] : []),
    ...(seesSomeone(m) ? [LOOK_RULE] : []),
    ...(identities.length ? ['For H3 scenes use the registered identities, select the reference role for both cast and scenery, and place scenery only where it appears. Audio tiles are voices, used only where their owner speaks. Leave unused tiles out.'] : []),
    mode === 'write'
      ? `Plan exactly ${scenes.length} segments, one per given scene, in the given order, keeping what each scene is about and fitting each scene to the transition it already has (seamless = the same take continues in the same place and moment; hard cut = a new camera setup; crossfade = a passage of time or a change of place).`
      : `Choose each segment's "transition" deliberately: "seamless" when the camera keeps rolling in the same place and moment (one continuous take split into parts, good for an ongoing action or movement), "cut" for a new camera setup — another angle, framing or a short jump within the action, "blend" for a crossfade that shows a passage of time, a change of place or a memory. The first segment's transition is ignored. Each segment is ${limits.min}-${limits.max} seconds in steps of ${limits.step ?? 0.1}; the segments' seconds must add up to the film's length given below${`, in exactly ${wantedFor(m).scenes ?? autoScenes(m, wantedFor(m).seconds, limits)} segments`}. Keep the given scenes that have inputs, in order.${pool.length ? ' List the chosen media in "inputs" of the scene(s) they belong to (its id like "m1"; "reference" for people, places, objects, style, clips and sound; "first"/"last" only for a picture that is the exact opening/closing frame; a scene takes either references or frames, not both). The media are listed in the order the user wants them in the story: unless the story needs otherwise, earlier media belong to earlier scenes.' : ''}${pool.some(x => x.everywhere) ? ' A medium marked IN EVERY SCENE is in every scene as a reference, so no scene uses "first"/"last" frames.' : ''}`,
    ...(mode === 'suggest' && m.render?.family ? ['This film is made with the LTX video model: use only "cut" and "blend" transitions, never "seamless". A picture placed in a scene is shown in it, so place pictures only as "first" or "last" frame, never as "reference".'] : []),
  ].join('\n');
  const user = [
    `Title: ${m.title}`, `Aspect: ${m.aspect}`, ...(mode === 'suggest' ? (() => { const w = wantedFor(m); return [`Film length: ${w.seconds} s in total`, w.scenes ? `Scenes: exactly ${w.scenes}` : `Scenes: exactly ${autoScenes(m, w.seconds, limits)} (as few as possible, each up to ${limits.max} s)`]; })() : []), '', 'Story:', brief?.text ?? '',
    ...(identities.length ? [`Permanent identities: ${JSON.stringify(identities)}`] : []),
    ...(mode === 'suggest' && pool.length ? ['', 'Media:', ...pool.map((x, n) => {
      const used = scenes.map((s, k) => (s.inputs && [s.inputs.first?.path, s.inputs.last?.path, s.inputs.source?.path, ...(s.inputs.refs ?? []).map(r => r.path)].includes(x.path) ? k + 1 : 0)).filter(Boolean);
      return `m${n + 1}. ${mediaWord(x.media)}${mediaRoleText(x)}${plannerMediaOwner(x)}${x.note?.trim() ? ` — ${clip(x.note.trim(), NOTE_CHARS)}` : ' (no description)'}${x.everywhere ? ' (IN EVERY SCENE: the user keeps it in every scene as the main reference; do not place it, and write every scene so it is in it)' : used.length ? ` (already placed by the user in scene ${used.join(', ')}; keep it there, do not place it)` : ''}`;
    })] : []),
    // The user's own scenes: their media are placed already, but the planner has to know what they show.
    ...(mode === 'write' && pool.some(x => x.note?.trim()) ? ['', 'What the user\'s media show (already placed; do not place them):', ...pool.map((x, n) => ({ x, n })).filter(({ x }) => x.note?.trim()).map(({ x, n }) => {
      const used = scenes.map((s, k) => (s.inputs && [s.inputs.first?.path, s.inputs.last?.path, s.inputs.source?.path, ...(s.inputs.refs ?? []).map(r => r.path)].includes(x.path) ? k + 1 : 0)).filter(Boolean);
      return `m${n + 1}. ${mediaWord(x.media)}${mediaRoleText(x)}${plannerMediaOwner(x)} — ${clip(x.note!.trim(), NOTE_CHARS)}${x.everywhere || (used.length && used.length === scenes.length) ? ' (in every scene)' : used.length ? ` (in scene ${used.join(', ')})` : ''}`;
    })] : []),
    ...(m.refmods?.length ? ['', 'In every scene (saved references; write every scene so they are in it):', ...m.refmods.map(r => `- ${refmodWord(r)}`)] : []),
    ...(scenes.length ? ['', 'Scenes:', ...scenes.map((i, n) => `${n + 1}. ${i.seconds ?? 0}s${n > 0 ? `, ${TRANSITION_WORD[itemTransition(i, n)]}` : ''}${sceneFamily(m, i) ? ', LTX video model: never seamless with its neighbours, pictures only as first or last frame' : ''} — ${clip(i.text.trim() || i.title.trim() || '(no description yet)', BEAT_CHARS)}${songMode(m) ? ` — ${songNote(m, i)}` : ''}${i.inputs ? ' — has the user\'s inputs' : ''}`)] : []),
    ...(songMode(m) && !scenes.some(i => sungIn(m, i.id) !== undefined) ? (() => { const all = plainLines(m.items.find(i => i.kind === 'music')?.timed); return all.length ? ['', 'Lyrics of the song (times not known):', clip(all.join(' / '), 3000)] : []; })() : []),
  ].join('\n');
  return { system, user, chars: system.length + user.length, size: textSize(system) + textSize(user) };
}

/** The usable entries of an answer's cast list, one per name. */
export function readCast(given: unknown, warnings: string[]): CastEntry[] {
  const cast: CastEntry[] = [];
  if (given === undefined) return cast;
  if (!Array.isArray(given)) { warnings.push('"cast" is not a list; the outline has no cast sheet.'); return cast; }
  for (const c of given.slice(0, 40) as Record<string, unknown>[]) {
    if (typeof c?.name !== 'string' || !clean(c.name) || c.name.length > 80 || typeof c.look !== 'string' || c.look.length > 600) { warnings.push('A cast entry without a usable name and look was left out.'); continue; }
    if (!cast.some(x => x.name.toLowerCase() === clean(c.name as string).toLowerCase())) cast.push({ name: clean(c.name), look: clean(c.look) });
  }
  return cast;
}
export const readStyle = (given: unknown): string | undefined => typeof given === 'string' && clean(given) ? clip(clean(given).replace(/\s+/g, ' '), STYLE_CHARS) : undefined;
/** Validates an outline answer through the same plan checks (lengths, transitions, media placement) with the beats as prompts. */
export function checkOutline(raw: unknown, m: MovieManifest, limits: SegmentLimits, mode: PlanMode): OutlineCheck {
  const o = raw as { lore?: unknown; style?: unknown; cast?: unknown; segments?: unknown } | null;
  if (!o || typeof o !== 'object') return { errors: ['The outline is not an object.'], warnings: [] };
  const warnings: string[] = [];
  const asPlan = { lore: o.lore, segments: Array.isArray(o.segments) ? o.segments.map((s: Record<string, unknown>) => s && typeof s === 'object' ? { ...s, prompt: s.beat ?? s.prompt } : s) : o.segments };
  const check: PlanCheck = checkPlan(asPlan, m, limits, mode);
  if (!check.plan) return { errors: check.errors, warnings: check.warnings };
  const cast = readCast(o.cast, warnings), style = readStyle(o.style);
  let plan = check.plan;
  if (mode === 'suggest') {
    // The wanted scene count is a requirement (a wrong one is asked again); the wanted length is reached as closely as the grid allows.
    const w = wantedFor(m);
    if (w.scenes && plan.segments.length !== w.scenes) return { errors: [`The outline has ${plan.segments.length} segments; exactly ${w.scenes} were asked for.`], warnings: check.warnings };
    const old = segs(m), fixed = plan.segments.map((_, n) => old[n] && (old[n].locked || old[n].state === 'done') ? old[n].seconds : undefined);
    const given = plan.segments.map(x => x.seconds), sum = given.reduce((a, v) => a + v, 0);
    // To a track of the user's own the film is fitted as it really comes out, so that both end together.
    const track = m.wanted?.seconds === undefined ? ownTrackSeconds(m) : undefined, few = w.scenes ? 0 : autoScenes(m, w.seconds, limits);
    if (few && plan.segments.length > few) warnings.push(`The planner made ${plan.segments.length} scenes; ${few} would be enough for ${w.seconds} s.`);
    const fitted = track ? fitToTrack(fitPlan(m, plan).segments.map((x, n) => ({ ...x, family: familyAt(m, n) })), given, track, limits, fixed) : fitLengths(given, w.seconds, limits, fixed), now = Math.round(fitted.reduce((a, v) => a + v, 0) * 1000) / 1000;
    const changed = fitted.some((v, n) => Math.abs(v - given[n]) > 1e-9);
    if (changed) plan = { ...plan, segments: plan.segments.map((x, n) => ({ ...x, seconds: fitted[n] })) };
    if (track) {
      const over = filmLength(fitPlan(m, plan).segments.map((x, n) => ({ ...x, family: familyAt(m, n) })), fitted) - track;
      if (over < -1e-3 || over > TRACK_OVER) warnings.push(`The film would be ${Math.round(Math.abs(over) * 10) / 10} s ${over < 0 ? 'shorter' : 'longer'} than the music; change the scenes' lengths or their number.`);
      else if (changed) warnings.push(`Scene lengths fitted to the music (${Math.round(track * 100) / 100} s).`);
    } else if (!changed && Math.abs(now - w.seconds) > 1e-6) warnings.push(`The scenes make ${now} s; ${w.seconds} s cannot be reached with ${plan.segments.length} scene(s) of ${limits.min}–${limits.max} s.`);
    else if (changed) {
      warnings.push(Math.abs(now - w.seconds) < 1e-6 ? `Scene lengths adjusted to ${w.seconds} s in total (the planner gave ${Math.round(sum * 1000) / 1000} s).`
        : `Scene lengths adjusted to ${now} s in total, as close to ${w.seconds} s as the scene limits allow (the planner gave ${Math.round(sum * 1000) / 1000} s).`);
    }
  }
  // In a suggested plan the one length line above says it all; the per-scene grid notes would only repeat it.
  const notes = mode === 'suggest' ? check.warnings.filter(x => !/ s became .* s \(MiniMax H3 takes/.test(x)) : check.warnings;
  return { outline: { plan: fitPlan(m, plan), cast, ...(style ? { style } : {}) }, errors: [], warnings: [...notes, ...warnings] };
}
export const parseOutline = (answer: string, m: MovieManifest, limits: SegmentLimits, mode: PlanMode): OutlineCheck => {
  try { return checkOutline(extractJson(answer), m, limits, mode); } catch (e) { return { errors: [e instanceof Error ? e.message : String(e)], warnings: [] }; }
};
/** The story bible as the story item keeps it: the lore, the style line and the cast sheet (later steps and rewrites read it back). */
export function bibleText(o: Pick<Outline, 'cast' | 'style'> & { plan: Pick<StoryPlan, 'lore'> }): string {
  const style = o.style ? `\n\nStyle: ${o.style}` : '';
  const cast = o.cast.length ? `\n\nCast:\n${o.cast.map(c => `- ${c.name}: ${c.look}`).join('\n')}` : '';
  return `${o.plan.lore}${style}${cast}`.slice(0, MOVIE_LIMITS.text);
}
/** Reads a story text back into lore, style line and cast sheet (as `bibleText` wrote it; any other text is all lore). */
export function parseBible(text: string): { lore: string; style?: string; cast: CastEntry[] } {
  const castAt = text.search(/\n\nCast:\n/), styleAt = text.search(/\n\nStyle: /);
  const cut = [castAt, styleAt].filter(n => n >= 0);
  const lore = (cut.length ? text.slice(0, Math.min(...cut)) : text).trim();
  const style = styleAt >= 0 ? text.slice(styleAt + 9).split('\n')[0].trim() || undefined : undefined;
  const cast = castAt >= 0 ? text.slice(castAt + 8).split('\n').map(l => /^- ([^:]{1,80}): (.+)$/.exec(l.trim())).filter((x): x is RegExpExecArray => !!x).map(x => ({ name: x[1].trim(), look: x[2].trim() })) : [];
  return { lore, ...(style ? { style } : {}), cast };
}

// --- step 2: one scene at a time ----------------------------------------------------------------------------------------------------

/** What one scene step needs to know: the story so far, its neighbours and how it is joined to them. */
export interface SceneContext {
  title: string; aspect: string; lore: string; style?: string; cast: CastEntry[]; identities?: ReturnType<typeof plannerIdentities>;
  index: number; total: number;
  scene: { title: string; beat: string; seconds: number; transition: Transition; inputs: string; /** Made with an LTX model instead of MiniMax H3. */ ltx?: true; /** Music video: what the song does in this scene. */ song?: string };
  /** Beats of the scenes before the previous one, oldest first (cut from the oldest when they do not fit). */
  storySoFar: { n: number; title: string; beat: string; transition: Transition }[];
  previous?: { title: string; beat: string; transition: Transition; text?: string; exit?: string };
  next?: { title: string; beat: string; transition: Exclude<Transition, 'first'>; text?: string; entry?: string };
  /** Beats after the next scene (where the story is heading). */
  later: { n: number; title: string; beat: string }[];
  /** A continuity problem a reviewer found in an earlier version of this scene: the rewrite must fix it. */
  fix?: string;
  /** A music video whose singer the user shows in a picture or saved reference. */
  singerSeen?: true;
}
/** The prompt length one scene may use with this answer budget: H3's limit, or less when the window is small. */
export const scenePromptMax = (answer: number) => Math.max(400, Math.min(promptLimit().maxChars, (answer - 300) * 3));
/** Room the style prefix takes in the shot text (`withStyle`). */
const styleRoom = (style?: string) => style ? style.length + 2 : 0;

/** One scene's request. What does not fit the window is cut in this order: older story so far, the lore, the cast of people not in the scene. */
export function sceneRequest(c: SceneContext, context: number): { system: string; user: string; chars: number; maxTokens: number; promptMax: number } {
  const maxTokens = answerTokens(context, Math.ceil(promptLimit().maxChars / 3) + 600);
  const promptMax = scenePromptMax(maxTokens) - styleRoom(c.style);
  const system = [
    `You write one scene (one shot) of a film for the ${c.scene.ltx ? 'LTX' : 'MiniMax H3'} video model, which makes picture and sound from your text. Answer with one JSON object only, no prose and no code fence.`,
    'Schema: {"prompt": string, "entry"?: string, "exit"?: string, "dialogue"?: [{"speaker": string, "line": string, "delivery"?: string}]}.',
    '"prompt" describes in the present tense what happens in this scene, every visible person by name with their look from the cast sheet, the place, the light, the camera and the sound. Name every speaker in "dialogue.speaker" exactly as the prompt names that person. "entry"/"exit" say what the frame looks like when the scene starts/ends.',
    ...(c.scene.ltx ? ['"prompt" is one flowing paragraph of 60 to 120 words: one continuous action, with the sounds woven in beside what makes them.'] : []),
    ...(c.identities?.length ? ['Also return activeCast as an array of permanent IDs for all on-screen characters, including silent ones, or [] for scenery only. Each dialogue row can include characterId and language (English language name), or voiceover: true for a narrator. Registered on-screen speakers need an owned voice. Put spoken words only in dialogue. Never give scenery a person ID. The supplied chronology, props and outcome must carry through the scene.'] : []),
    CONTINUITY_RULES,
    ...(c.scene.song ? [c.singerSeen ? `${SONG_RULES} ${SINGER_RULE}` : SONG_RULES] : []),
    `Prompt, entry, exit and dialogue together stay under ${promptMax} characters. Write only this scene.`,
  ].join('\n');
  const t = c.scene.transition;
  const head = [
    `Film: ${c.title}`, `Aspect: ${c.aspect}`,
    ...(c.identities?.length ? [`Permanent identities: ${JSON.stringify(c.identities)}`] : []),
    ...(c.style ? [`Visual style of the whole film: ${c.style}`] : []),
    ...(c.previous ? ['', `Previous scene ${c.index} "${c.previous.title}"${c.index > 1 ? ` (${TRANSITION_WORD[c.previous.transition]})` : ''}: ${c.previous.beat}`,
      ...(c.previous.text ? [`As it was written: ${clip(c.previous.text, 1500)}`] : []),
      ...(c.previous.exit ? [`It ends with: ${c.previous.exit}`] : [])] : []),
    '', `THIS SCENE ${c.index + 1} of ${c.total}: "${c.scene.title}", ${c.scene.seconds} s.`, TRANSITION_IN[t],
    `What happens: ${c.scene.beat}`, ...(c.scene.song ? [`The song: ${c.scene.song}. Make the picture fit these words${c.scene.song.includes('nobody sings') ? '' : '; the singer is seen singing them, face to the camera, the mouth clearly visible'}.`] : []), `Inputs: ${c.scene.inputs}`,
    ...(c.next ? ['', `Next scene "${c.next.title}" (${TRANSITION_WORD[c.next.transition]}): ${c.next.beat}`,
      ...(c.next.text ? [`It is written as: ${clip(c.next.text, 800)}`] : []), ...(c.next.entry ? [`It starts with: ${c.next.entry}`] : []),
      TRANSITION_OUT[c.next.transition]] : ['', 'This is the last scene: resolve the story.']),
    ...(c.later.length ? ['', 'Later:', ...c.later.map(x => `${x.n}. "${x.title}": ${x.beat}`)] : []),
    ...(c.fix ? ['', `A continuity review found this problem in an earlier version of this scene; fix it: ${c.fix}`] : []),
  ].join('\n');
  const budget = inputChars(context, maxTokens) - textSize(system) - textSize(head) - 80;
  const named = (who: CastEntry) => [c.scene.title, c.scene.beat, c.previous?.beat ?? '', c.next?.beat ?? '', c.previous?.text ?? ''].some(x => x.toLowerCase().includes(who.name.toLowerCase()));
  const castLines = (list: CastEntry[]) => list.length ? `Cast sheet (write each look exactly like this whenever the person is visible):\n${list.map(x => `- ${x.name}: ${x.look}`).join('\n')}` : '';
  let cast = castLines(c.cast);
  const soFarLine = (x: SceneContext['storySoFar'][number]) => `${x.n}. "${x.title}"${x.n > 1 ? ` (${TRANSITION_WORD[x.transition]})` : ''}: ${x.beat}`;
  let soFar = c.storySoFar.map(soFarLine);
  const size = () => textSize(cast) + soFar.reduce((a, l) => a + textSize(l) + 1, 0) + 40;
  // Drop the oldest story first (but keep the very beginning), then the cast of people not in this part of the story.
  while (soFar.length > 1 && size() + 200 > budget) soFar.splice(1, 1);
  if (size() + 200 > budget) cast = castLines(c.cast.filter(named));
  while (soFar.length && size() + 200 > budget) soFar.shift();
  const loreRoom = Math.max(0, budget - size() - 20);
  const user = [
    `Story bible: ${clipSize(c.lore, loreRoom)}`,
    ...(cast ? ['', cast] : []),
    ...(soFar.length ? ['', 'Story so far:', ...soFar] : []),
    '', head,
  ].join('\n');
  return { system, user, chars: system.length + user.length, maxTokens, promptMax };
}

/** Validates one scene answer: usable text, dialogue spoken by people the prompt names, and the whole shot text within `promptMax`. */
export function checkScene(raw: unknown, promptMax: number): SceneCheck {
  const errors: string[] = [];
  const o = raw as Record<string, unknown> | null;
  if (!o || typeof o !== 'object') return { errors: ['The scene is not an object.'] };
  const str = (k: string, required: boolean) => {
    const v = o[k];
    if (v === undefined && !required) return undefined;
    if (typeof v !== 'string' || (required && !clean(v))) { errors.push(`"${k}" must be text.`); return undefined; }
    return clean(v);
  };
  const prompt = str('prompt', true), entry = str('entry', false), exit = str('exit', false);
  const dialogue: WrittenScene['dialogue'] = [];
  if (o.dialogue !== undefined) {
    if (!Array.isArray(o.dialogue) || o.dialogue.length > MOVIE_LIMITS.dialogue) errors.push(`"dialogue" must be a list of at most ${MOVIE_LIMITS.dialogue} lines.`);
    else for (const d of o.dialogue as Record<string, unknown>[]) {
      if (typeof d?.speaker !== 'string' || !clean(d.speaker) || d.speaker.length > 80 || typeof d.line !== 'string' || !clean(d.line) || d.line.length > 1000 || (d.delivery !== undefined && (typeof d.delivery !== 'string' || d.delivery.length > 200))) { errors.push('A dialogue line needs a speaker (up to 80 characters) and a line (up to 1000).'); continue; }
      dialogue.push({ speaker: clean(d.speaker), line: clean(d.line),
        ...(typeof d.characterId === 'string' ? { characterId: d.characterId } : {}),
        ...(typeof d.language === 'string' ? { language: d.language } : {}),
        ...(d.voiceover === true ? { voiceover: true as const } : {}), ...(d.delivery ? { delivery: clean(d.delivery as string) } : {}) });
    }
  }
  const activeCast = o.activeCast;
  if (activeCast !== undefined && (!Array.isArray(activeCast) || activeCast.length > 32 ||
    activeCast.some(id => typeof id !== 'string' || !/^[A-Za-z0-9_-]{1,80}$/.test(id)) ||
    new Set(activeCast).size !== activeCast.length)) errors.push('activeCast must contain distinct permanent character IDs.');
  if (errors.length || !prompt) return { errors };
  const total = shotLength({ prompt, entry, exit, dialogue });
  if (total > promptMax) return { errors: [`The scene is ${total} characters; it must stay under ${promptMax}.`] };
  if (entry && entry.length > 2000) return { errors: ['"entry" must be at most 2000 characters.'] };
  if (exit && exit.length > 2000) return { errors: ['"exit" must be at most 2000 characters.'] };
  return { scene: { prompt, ...(Array.isArray(activeCast) ? { activeCast } : {}), ...(entry ? { entry } : {}), ...(exit ? { exit } : {}), dialogue }, errors: [] };
}
/** Length of the shot text H3 receives (`shotPrompt`): prompt, entry, the spoken lines, exit. */
const shotLength = (w: WrittenScene) => [w.prompt, w.entry ? `At the start: ${w.entry}` : '', ...w.dialogue.map(d => `${d.speaker} says: "${d.line}"${d.delivery ? ` (${d.delivery})` : ''}.`), w.exit ? `At the end: ${w.exit}` : ''].filter(Boolean).join(' ').length;
export const parseScene = (answer: string, promptMax: number): SceneCheck => {
  try { return checkScene(extractJson(answer), promptMax); } catch (e) { return { errors: [e instanceof Error ? e.message : String(e)] }; }
};

/** What the planner is told about a scene's inputs in a scene step: kinds, roles and notes, never a file. */
function plannedInputsLine(m: MovieManifest, list: readonly PlannedInput[] | undefined, own?: string): string {
  const parts = (list ?? []).flatMap(i => {
    const x = mediumAt(m, i.media);
    if (!x) return [];
    const note = x.note?.trim() ? ` (${clip(x.note.trim(), NOTE_CHARS)})` : '';
    return i.role === 'reference' ? `reference ${mediaWord(x.media)}${plannerMediaOwner(x)}${note}` : `${i.role} frame: a picture${note}`;
  });
  if (own) parts.unshift(own);
  if (!plannerIdentities(m).length && m.refmods?.length) parts.push(...m.refmods.map(r => `in every scene: ${refmodWord(r)}`));
  return parts.join('; ') || 'none (text only)';
}
/**
 * The scene context of outline scene `n`, with what earlier scene steps wrote (the previous scene's text and exit keep a seamless or
 * cut scene continuous) and, when rewriting after a review, the next scene's text too.
 */
export function outlineSceneContext(m: MovieManifest, o: Outline, n: number, written: readonly (WrittenScene | null)[], ownInputs: (n: number) => string | undefined = () => undefined, fix?: string): SceneContext {
  const list = o.plan.segments, s = list[n], prev = list[n - 1], next = list[n + 1];
  const nextTransition = transitionOf(next, n + 1);
  return {
    identities: familyAt(m, n) ? [] : plannerIdentities(m), title: m.title, aspect: m.aspect, lore: o.plan.lore, ...(o.style ? { style: o.style } : {}), cast: o.cast, index: n, total: list.length,
    ...(songMode(m) && seesSomeone(m) ? { singerSeen: true as const } : {}),
    scene: { title: s.title, beat: s.prompt, seconds: s.seconds, transition: transitionOf(s, n), inputs: plannedInputsLine(m, s.inputs, ownInputs(n)), ...(familyAt(m, n) ? { ltx: true as const } : {}), ...(songMode(m) ? { song: songNote(m, segs(m)[n]) } : {}) },
    storySoFar: list.slice(0, Math.max(0, n - 1)).map((x, k) => ({ n: k + 1, title: x.title, beat: x.prompt, transition: transitionOf(x, k) })),
    ...(prev ? { previous: { title: prev.title, beat: prev.prompt, transition: transitionOf(prev, n - 1), ...(written[n - 1] ? { text: written[n - 1]!.prompt } : {}), ...(written[n - 1]?.exit ? { exit: written[n - 1]!.exit } : {}) } } : {}),
    ...(next && nextTransition !== 'first' ? { next: { title: next.title, beat: next.prompt, transition: nextTransition, ...(written[n + 1] ? { text: written[n + 1]!.prompt } : {}), ...(written[n + 1]?.entry ? { entry: written[n + 1]!.entry } : {}) } } : {}),
    later: list.slice(n + 2, n + 4).map((x, k) => ({ n: n + 3 + k, title: x.title, beat: x.prompt })),
    ...(fix ? { fix } : {}),
  };
}

// --- step 3: the continuity review ----------------------------------------------------------------------------------------------------

export interface ContinuityIssue { scene: number; problem: string }
/** Up to this many scenes are reviewed together; neighbouring windows share one scene so no seam goes unchecked. */
const REVIEW_SCENES = 8;
const REVIEW_TOKENS = 1024;
/**
 * A long text for the reviewer, cut at the last full sentence and marked, never mid-word: a reviewer shown a text that stops mid-sentence
 * reports it as an incomplete scene (it did, for every scene, in 0.3.52).
 */
export function sentences(text: string, max: number): string {
  if (text.length <= max) return text;
  const head = text.slice(0, max), end = Math.max(head.lastIndexOf('. '), head.lastIndexOf('! '), head.lastIndexOf('? '), head.lastIndexOf('.\n'));
  return `${end > max / 3 ? head.slice(0, end + 1) : head.slice(0, head.lastIndexOf(' ') > 0 ? head.lastIndexOf(' ') : max)} [shortened for this review]`;
}
const reviewLine = (o: Outline, written: readonly (WrittenScene | null)[], n: number) => {
  const s = o.plan.segments[n], w = written[n];
  return [`${n + 1}. "${s.title}" (${n === 0 ? 'opening' : TRANSITION_WORD[transitionOf(s, n)]}), ${s.seconds} s`,
    ...(w?.entry ? [`   Starts: ${sentences(w.entry, 400)}`] : []), `   What happens: ${sentences(w?.prompt ?? s.prompt, 1500)}`, ...(w?.exit ? [`   Ends: ${sentences(w.exit, 400)}`] : [])].join('\n');
};
const reviewSystem = [
  'You are the continuity supervisor of a film. Read the scenes in order and find only real continuity breaks: a person, object, place, time of day, weather, clothing or position that contradicts an earlier scene; a seamless scene that does not start exactly where the previous one ended; a hard cut or crossfade that makes the story jump in a way the audience cannot follow; a scene that restarts or repeats the story instead of moving it forward. Do not report style or taste. Long scene texts may be shortened for this review and are then marked "[shortened for this review]"; a shortened or brief text is never a problem, and how a scene ends is in "Ends".',
  'Answer with one JSON object only, no prose and no code fence. Schema: {"issues": [{"scene": number, "problem": string}]}: "scene" is the number of the scene to rewrite, "problem" says in one sentence what is wrong and how it should be. An empty list means the scenes hold together.',
].join('\n');
/** The scene windows of a review, each sized for the window: [first, last] scene indices, neighbouring windows sharing a scene. */
export function reviewWindows(o: Outline, written: readonly (WrittenScene | null)[], context: number): [number, number][] {
  const budget = inputChars(context, answerTokens(context, REVIEW_TOKENS)) - reviewSystem.length - 400 - textSize(o.style ?? '') - o.cast.reduce((a, c) => a + textSize(c.name + c.look) + 4, 0);
  const total = o.plan.segments.length, out: [number, number][] = [];
  let start = 0;
  while (start < total - 1 || (start === 0 && total === 1)) {
    let end = start, size = textSize(reviewLine(o, written, start));
    while (end + 1 < total && end - start + 1 < REVIEW_SCENES && size + textSize(reviewLine(o, written, end + 1)) + 1 <= budget) { end++; size += textSize(reviewLine(o, written, end)) + 1; }
    out.push([start, end]);
    if (end >= total - 1) break;
    start = end > start ? end : end + 1;
  }
  return out;
}
/** One review request over scenes `from`..`to` (indices), with the style and the cast sheet. */
export function reviewRequest(o: Outline, written: readonly (WrittenScene | null)[], from: number, to: number): { system: string; user: string; chars: number; maxTokens: number } {
  const user = [
    ...(o.style ? [`Visual style: ${o.style}`] : []),
    ...(o.cast.length ? ['Cast sheet:', ...o.cast.map(c => `- ${c.name}: ${c.look}`)] : []),
    '', `Scenes ${from + 1}–${to + 1} of ${o.plan.segments.length}:`,
    ...Array.from({ length: to - from + 1 }, (_, k) => reviewLine(o, written, from + k)),
  ].join('\n');
  return { system: reviewSystem, user, chars: reviewSystem.length + user.length, maxTokens: REVIEW_TOKENS };
}
/** The issues of a review answer inside its window (one entry per scene; several problems are joined). */
export function parseReview(answer: string, from: number, to: number): { issues: ContinuityIssue[]; errors: string[] } {
  let raw: unknown;
  try { raw = extractJson(answer); } catch (e) { return { issues: [], errors: [e instanceof Error ? e.message : String(e)] }; }
  const list = (raw as { issues?: unknown } | null)?.issues;
  if (!Array.isArray(list)) return { issues: [], errors: ['The review has no "issues" list.'] };
  const by = new Map<number, string[]>();
  for (const x of list.slice(0, 32) as Record<string, unknown>[]) {
    const n = typeof x?.scene === 'number' ? Math.round(x.scene) : typeof x?.scene === 'string' ? Number.parseInt(x.scene, 10) : NaN;
    if (!Number.isFinite(n) || n < from + 1 || n > to + 1 || typeof x.problem !== 'string' || !clean(x.problem)) continue;
    // Not a continuity break: complaints about the review's own shortened texts.
    if (/\b(incomplete|mid-?sentence|cut off|truncat|shortened|unfinished)/i.test(x.problem)) continue;
    by.set(n, [...(by.get(n) ?? []), clip(clean(x.problem), 400)]);
  }
  return { issues: [...by].map(([scene, p]) => ({ scene, problem: p.join(' ') })), errors: [] };
}

// --- step 4: the music, and putting it together ---------------------------------------------------------------------------------------

/** The music request of a stepped plan: the story bible and the scene beats with their times (lyrics can follow the scenes). */
export function outlineMusicRequest(m: MovieManifest, o: Outline): { system: string; user: string; chars: number } {
  const brief = m.items.find(i => i.id === 'brief');
  let t = 0;
  const lines = o.plan.segments.map((s, n) => { const from = t; t += s.seconds; return `${n + 1}. ${Math.round(from * 10) / 10}–${Math.round(t * 10) / 10} s — ${clip(s.prompt, BEAT_CHARS)}`; });
  const system = ['You are a film composer. Answer with one JSON object only, no prose and no code fence.', `Schema: {"music": ${musicSchema(m)}}.`, ...musicInstructions(m),
    'When there are lyrics, let their sections follow the scenes and their times.'].join('\n');
  const user = [`Title: ${m.title}`, '', 'Story:', brief?.text ?? '', '', 'Story bible:', clip(bibleText(o), 3000), '', 'Scenes:', ...lines].join('\n');
  return { system, user, chars: system.length + user.length };
}
/** The film's style at the start of a shot text, so every shot — cut or not — is rendered in the same look (once; never twice). */
export function withStyle(prompt: string, style?: string): string {
  if (!style || prompt.toLowerCase().includes(style.toLowerCase())) return prompt;
  return `${style.replace(/[\s.]+$/, '')}. ${prompt}`;
}

/**
 * The finished plan: the outline's structure with every scene's written text, validated once more against the movie as it is now (scene
 * count when writing, lengths, media placement). Every shot text starts with the film's style; a seamless scene that left its start
 * open starts where the previous scene ended. The bible (lore, style, cast sheet) becomes the story text; the music joins when suggested.
 */
export function composePlan(m: MovieManifest, o: Outline, written: readonly (WrittenScene | null)[], limits: SegmentLimits, mode: PlanMode, music?: Pick<StoryPlan, 'music' | 'musicLyrics' | 'musicBpm'>): PlanCheck {
  const ids = new Map((m.media ?? []).map((x, n) => [x.path, `m${n + 1}`]));
  const missing = written.map((w, n) => w ? -1 : n).filter(n => n >= 0);
  if (written.length !== o.plan.segments.length || missing.length) return { errors: [`Scenes not written yet: ${missing.map(n => n + 1).join(', ')}.`], warnings: [] };
  const raw = {
    lore: bibleText(o),
    segments: o.plan.segments.map((s, n) => {
      const w = written[n]!, entry = w.entry ?? (s.continuous && n > 0 ? written[n - 1]!.exit : undefined);
      return {
        title: s.title, prompt: withStyle(w.prompt, o.style), seconds: s.seconds,
        transition: transitionOf(s, n) === 'first' ? 'cut' : transitionOf(s, n), ...(s.blend ? { blend: s.blend } : {}),
        ...(entry ? { entry } : {}), ...(w.exit ? { exit: w.exit } : {}),
        dialogue: w.dialogue, ...(w.activeCast ? { activeCast: w.activeCast } : {}),
        ...(s.inputs?.length ? { inputs: s.inputs.filter(i => ids.has(i.media)).map(i => ({ media: ids.get(i.media), role: i.role })) } : {}),
      };
    }),
    ...(mode === 'suggest' && music && (music.music || music.musicLyrics || music.musicBpm) ? { music: { ...(music.music ? { style: music.music } : {}), ...(music.musicLyrics ? { lyrics: music.musicLyrics } : {}), ...(music.musicBpm ? { bpm: music.musicBpm } : {}) } } : {}),
  };
  const check = checkPlan(raw, m, limits, mode);
  const gone = goneMedia(m, o.plan.segments).map(x => `${fileName(x.path)} is no longer in the media: scene ${x.scenes.join(', ')} ${x.scenes.length > 1 ? 'were' : 'was'} planned with it and ${x.scenes.length > 1 ? 'are' : 'is'} written without it.`);
  return gone.length ? { ...check, warnings: [...gone, ...check.warnings] } : check;
}

// --- a single scene rewritten on its own ----------------------------------------------------------------------------------------------

/** The context of an existing scene for *Rewrite with the planner*: the story text as the bible, its transitions and neighbours' texts. */
export function existingSceneContext(m: MovieManifest, id: string, inputs: string): SceneContext | undefined {
  const list = segs(m), n = list.findIndex(i => i.id === id);
  if (n < 0) return undefined;
  const bible = parseBible(m.items.find(i => i.kind === 'story')?.text.trim() || m.items.find(i => i.id === 'brief')?.text.trim() || '');
  const s = list[n], prev = list[n - 1], next = list[n + 1];
  const beat = (i: MovieItem) => clip(i.text.trim() || i.title.trim() || '(no description yet)', BEAT_CHARS);
  const name = (i: MovieItem, k: number) => i.title.trim() || `Scene ${k + 1}`;
  const nextTransition = itemTransition(next, n + 1);
  return {
    identities: sceneFamily(m, s) ? [] : plannerIdentities(m), title: m.title, aspect: m.aspect, lore: bible.lore, ...(bible.style ? { style: bible.style } : {}), cast: bible.cast, index: n, total: list.length,
    ...(songMode(m) && seesSomeone(m) ? { singerSeen: true as const } : {}),
    scene: { title: name(s, n), beat: s.text.trim() || s.title.trim() || 'Invent a scene that fits between its neighbours.', seconds: s.seconds ?? 5, transition: itemTransition(s, n), inputs, ...(sceneFamily(m, s) ? { ltx: true as const } : {}), ...(songMode(m) ? { song: songNote(m, s) } : {}) },
    storySoFar: list.slice(0, Math.max(0, n - 1)).map((x, k) => ({ n: k + 1, title: name(x, k), beat: beat(x), transition: itemTransition(x, k) })),
    ...(prev ? { previous: { title: name(prev, n - 1), beat: beat(prev), transition: itemTransition(prev, n - 1), ...(prev.text.trim() ? { text: prev.text.trim() } : {}), ...(prev.exit?.trim() ? { exit: prev.exit.trim() } : {}) } } : {}),
    ...(next && nextTransition !== 'first' ? { next: { title: name(next, n + 1), beat: beat(next), transition: nextTransition, ...(next.text.trim() ? { text: next.text.trim() } : {}), ...(next.entry?.trim() ? { entry: next.entry.trim() } : {}) } } : {}),
    later: list.slice(n + 2, n + 4).map((x, k) => ({ n: n + 3 + k, title: name(x, n + 2 + k), beat: beat(x) })),
  };
}
