import { hasAuthoredDialogue, hasMovieCast, movieCast } from './movieManifest.ts';
const protectsScene = (scene: MovieItem) => !!scene.locked || hasAuthoredDialogue(scene);
/**
 * Movie Maker story planning (UX-22d3, no endpoint call): the prompt that asks a Prompt Forge LLM for a structured plan, the strict
 * parser/validator of what comes back, a diff the user approves, and the application of an approved plan to the manifest. Locked and
 * manual content is never overwritten, every change is a revision, and stale/rerun bookkeeping reuses the manifest core. Nothing here
 * sends anything: `plannerRequest` only builds the text and states what it contains so the caller can disclose the transfer first.
 */
import { songMode, staleMovedScenes, BLEND_LIMITS, MOVIE_LIMITS, MUSIC_TEXT_LIMITS, arrangeScenes, mediaRef, mediaRoleText, musicOn, newItem, reviseItem, downstream, sceneFiles, placedByUser, ensureEverywhere, cutForeignSeams, familyAt, sceneFamily, type MovieDialogue, type MovieItem, type MovieManifest, type SceneInputs, type SceneOrder, type SceneRef, type SceneRefMod, type SegmentLimits } from './movieManifest.ts';

/**
 * Where the planner puts a pool file, as a reference or a frame. `media` is the file's path, which is unique in `MovieManifest.media`: a
 * plan outlives changes of the pool, so a position (the `m1`, `m2` a request uses) is only ever valid inside that one request.
 */
export interface PlannedInput { media: string; role: 'reference' | 'first' | 'last' }
/** `blend`: crossfade seconds into this scene (a *Blend* transition; never with `continuous`). */
/** `forged`: `prompt` was written by the scene model's Prompt Forge writer (a finished prompt, see `movieForge.ts`). */
export interface PlannedSegment { title: string; prompt: string; seconds: number; continuous: boolean; blend?: number; entry?: string; exit?: string; dialogue: MovieDialogue[]; inputs?: PlannedInput[]; forged?: boolean; /** With `forged`: the planner's own text and what the prompt was written from (`MovieItem.draft`). */ draft?: string; forgedFrom?: string; activeCast?: string[]; directorIssue?: string }
/**
 * `music`: the style of the music bed fitting the film (suggest only); `musicLyrics` its sung words when the movie asks the planner for
 * lyrics, `musicBpm` its tempo. Length, model and mix stay DEAS' deterministic defaults.
 */
export interface StoryPlan { lore: string; segments: PlannedSegment[]; music?: string; musicLyrics?: string; musicBpm?: number }
export interface PlanCheck { plan?: StoryPlan; errors: string[]; warnings: string[] }
/** `suggest`: the planner proposes the scene list from the story (scenes with inputs are kept). `write`: it writes the user's scenes, keeping their number, lengths, continuity and inputs. */
export type PlanMode = 'suggest' | 'write';

const SEGMENT_MAX = 60;
/** MiniMax H3's prompt length from family data (`video.prompt.maxChars`, unverified); 4000 when the family declares none. */
export function promptLimit(familyId = 'minimax-h3'): { maxChars: number; unverified: boolean } {
  const p = (families as { id: string; video?: { prompt?: { maxChars?: number; unverified?: boolean } } }[]).find(f => f.id === familyId)?.video?.prompt;
  return p?.maxChars ? { maxChars: p.maxChars, unverified: p.unverified !== false } : { maxChars: 4000, unverified: true };
}
/** MiniMax H3's reference counts, as Generate's References editor enforces them (`ReferencesPanel.tsx::over`): at most 12 items, 9 pictures, 3 clips, 3 sounds. */
export function withinH3References(kinds: readonly (string | undefined)[]): boolean {
  const n = (k: string) => kinds.filter(x => x === k).length;
  return kinds.length <= 12 && n('image') <= 9 && n('video') <= 3 && n('audio') <= 3;
}
export const fileName = (path: string) => path.split(/[\\/]/).pop() || path;
const clean = (s: string) => s.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, '').trim();
const segs = (m: MovieManifest) => m.items.filter(i => i.kind === 'segment');
/** What the planner is told about a scene's inputs: kinds, roles, labels and the user's own notes — never a file or its name. */
export function inputsLine(i: MovieItem, ltx = !!i.family): string {
  const v = i.inputs; if (!v) return 'no inputs';
  const parts: string[] = [];
  if (v.first) parts.push('first frame: a picture');
  if (v.last) parts.push('last frame: a picture');
  if (v.source) parts.push('source clip to follow');
  for (const r of v.refs ?? []) {
    const what = r.media === 'image' ? 'picture' : r.media === 'audio' || r.mediaMode === 'audio' ? 'sound' : 'clip';
    const note = [r.label, r.description, r.instructions].filter(Boolean).join(' — ');
    parts.push(`${ltx ? `keyframe at ${r.second} s, a` : 'reference'} ${what}${note ? ` (${note})` : ''}`);
  }
  for (const r of v.refmods ?? []) parts.push(refmodWord(r));
  return parts.join('; ');
}
/** A RefMod as the planner is told about it: what it holds and the user's words, never its file name. */
export const refmodWord = (r: SceneRefMod): string => `saved reference${r.kinds?.length ? ` (${r.kinds.join(' and ')})` : ''}${r.description.trim() ? `: ${r.description.trim().slice(0, 400)}` : ''}`;

export function plannerIdentities(m: MovieManifest) {
  if (songMode(m) || !hasMovieCast(m)) return [];
  try {
    return movieCast(m).map(person => ({ id: person.id, name: person.name,
      voice: !!m.media?.some(file => file.characterId === person.id && file.media === 'audio') }));
  } catch { return []; }
}
export const plannerMediaOwner = (file: NonNullable<MovieManifest['media']>[number]) =>
  file.characterId ? ` [identity ${file.characterId}; ${file.media === 'audio' ? 'voice' : 'visual'}]` : '';
const musicItem = (m: MovieManifest) => m.items.find(i => i.kind === 'music');
/** Seconds the music has to fill (the track is always as long as the film): the planned scenes, else the film length asked for, else the movie's target. */
const filmSeconds = (m: MovieManifest) => Math.max(1, Math.ceil(segs(m).reduce((a, i) => a + (i.seconds ?? 0), 0) || m.wanted?.seconds || m.targetSeconds));
const languageName = (code: string) => { try { return new Intl.DisplayNames(['en'], { type: 'language' }).of(code) ?? code; } catch { return code; } };
/** The music part of the schema: lyrics only when the movie asks the planner for them (the music item's *vocals*). */
export const musicSchema = (m: MovieManifest) => `{"style": string, "bpm"?: number${musicItem(m)?.vocals ? ', "lyrics": string' : ''}}`;
/** What the planner is told about the music: instrumental unless lyrics are asked for; a style the user chose is kept. */
export function musicInstructions(m: MovieManifest): string[] {
  const mu = musicItem(m), style = mu?.text.trim(), secs = filmSeconds(m);
  // Sung words come out at roughly 2-3 per second, so the lyrics must be sized for the track's real length - otherwise the model drops or rushes lines and the track sounds nothing like the plan.
  const words = Math.max(6, Math.round(secs * 2.5));
  const lines = mu?.vocals
    ? [`"music" is a song that fits the track's length (about ${secs} s): "style" names genre, mood, instruments, tempo, the vocal type and the sung language as comma-separated tags - never the word "instrumental" when lyrics are wanted; "lyrics" are song lyrics in ${languageName(mu.language ?? 'en')} with section tags like [Verse] and [Chorus], at most about ${words} sung words in total (a short verse and chorus for ${secs} s - long lyrics cannot be sung in that time); "bpm" is the tempo as a whole number.`]
    : [`"music.style" describes an instrumental music bed that fits the track's length (about ${secs} s): genre, mood, instruments and tempo as comma-separated tags, starting with "instrumental", no lyrics and no vocal tags. "music.bpm" is its tempo as a whole number.`];
  if (style) lines.push(`The music style is chosen by the user: "${style.slice(0, 600)}". Repeat it unchanged in "music.style"${mu?.vocals ? ' and write the lyrics for it' : ''}.`);
  return lines;
}
/** The request for the planner and a plain statement of what it contains (input files are never part of it). */
export function plannerRequest(m: MovieManifest, limits: SegmentLimits, mode: PlanMode = 'suggest'): { system: string; user: string; disclosure: { scenes: number; storyCharacters: number; inputsNotSent: number } } {
  const brief = m.items.find(i => i.id === 'brief');
  const scenes = segs(m);
  const sceneSchema = mode === 'write'
    ? '{"title": string, "prompt": string, "entry"?: string, "exit"?: string, "dialogue"?: [{"speaker": string, "line": string, "delivery"?: string}]}'
    : '{"title": string, "prompt": string, "seconds": number, "continuous": boolean, "entry"?: string, "exit"?: string, "dialogue"?: [{"speaker": string, "line": string, "delivery"?: string}], "inputs"?: [{"media": string, "role": "reference" | "first" | "last"}]}';
  const pool = m.media ?? [];
  const system = [
    'You are a film planner. Answer with one JSON object only, no prose and no code fence.',
    `Schema: {"lore": string, "segments": [${sceneSchema}]${mode === 'suggest' && musicOn(m) ? `, "music"?: ${musicSchema(m)}` : ''}}.`,
    '"lore" is the shared story bible (setting, characters, chronology, tone). Each segment is one scene/shot. "prompt" describes what happens in the scene, which persons are in it (by name, with their look) and the camera. Name every speaker in "dialogue.speaker" exactly as the prompt names that person. Use "entry"/"exit" for what the scene looks like when it starts/ends.',
    mode === 'write'
      ? `Write exactly ${scenes.length} segments, one per given scene, in the given order. Do not change their number, lengths or continuity; use every input a scene lists.`
      : `"continuous" is true only when the scene continues the previous one without a cut (the first is never continuous). Each segment is ${limits.min}-${limits.max} seconds in steps of ${limits.step ?? 0.1}; the movie's length is the sum. Keep the given scenes that have inputs, in order, and use every input.${pool.length ? ' Every listed medium must appear in "inputs" of the scene(s) it belongs to (its id like "m1"; "reference" for people, places, objects, style, clips and sound; "first"/"last" only for a picture that is the exact opening/closing frame; a scene takes either references or frames, not both).' : ''}`,
    ...(mode === 'suggest' && musicOn(m) ? musicInstructions(m) : []),
  ].join('\n');
  const user = [
    `Title: ${m.title}`, `Aspect: ${m.aspect}`, '', 'Story:', brief?.text ?? '',
    ...(mode === 'suggest' && pool.length ? ['', 'Media:', ...pool.map((x, n) => { const used = placedByUser(m, x.path).map(id => scenes.findIndex(sc => sc.id === id) + 1); return `m${n + 1}. ${x.media === 'image' ? 'picture' : x.media === 'video' ? 'clip' : 'sound'}${mediaRoleText(x)}${x.note?.trim() ? ` — ${x.note.trim()}` : ' (no description)'}${used.length ? ` (already placed by the user in scene ${used.join(', ')}; keep it there, do not place it)` : ''}`; })] : []),
    ...(scenes.length ? ['', 'Scenes:', ...scenes.map((i, n) => `${n + 1}. ${i.seconds ?? 0}s${n > 0 && i.continuous ? ', continues the previous scene' : ''} — ${i.text.trim() || i.title.trim() || '(no description yet)'} — inputs: ${inputsLine(i)}`)] : []),
  ].join('\n');
  return { system, user, disclosure: { scenes: scenes.length, storyCharacters: (brief?.text ?? '').length, inputsNotSent: scenes.reduce((n, i) => n + sceneFiles(i).length, 0) + pool.length } };
}

/**
 * Closes what a small model left unbalanced: brackets closed in the wrong order or not at all, and trailing commas — the common ways a
 * long JSON answer breaks (seen with 9B models: `…}]}]` instead of `…}]}`, or the last `}` missing). Strings are left untouched.
 */
export function repairJson(text: string): string {
  const out: string[] = [], stack: string[] = [];
  let inString = false, escaped = false;
  for (const ch of text) {
    if (inString) { out.push(ch); if (escaped) escaped = false; else if (ch === '\\') escaped = true; else if (ch === '"') inString = false; continue; }
    if (ch === '"') { inString = true; out.push(ch); continue; }
    if (ch === '{' || ch === '[') { stack.push(ch === '{' ? '}' : ']'); out.push(ch); continue; }
    if (ch === '}' || ch === ']') {
      if (!stack.includes(ch)) continue; // a closer nothing opened: dropped
      while (stack.length && stack[stack.length - 1] !== ch) out.push(stack.pop()!); // close what was left open inside
      stack.pop(); out.push(ch); continue;
    }
    out.push(ch);
  }
  if (inString) out.push('"');
  while (stack.length) out.push(stack.pop()!);
  return out.join('').replace(/,(\s*[}\]])/g, '$1');
}
/** Pulls the JSON object out of an answer (a fenced block or surrounding prose is tolerated, several objects are not; broken brackets are repaired). */
export function extractJson(text: string): unknown {
  const fenced = /```(?:json)?\s*([\s\S]*?)```/i.exec(text);
  const body = (fenced ? fenced[1] : text).trim();
  const start = body.indexOf('{'), end = body.lastIndexOf('}');
  if (start < 0) throw new Error('The answer holds no JSON object.');
  if (end > start) { try { return JSON.parse(body.slice(start, end + 1)); } catch { /* repaired below */ } }
  try {
    const repaired = repairJson(body.slice(start));
    return JSON.parse(repaired.slice(0, repaired.lastIndexOf('}') + 1));
  } catch { throw new Error('The answer is not valid JSON.'); }
}

/** Strict validation against the model's segment limits (and, when writing, the user's scenes). Errors block applying. */
export function checkPlan(raw: unknown, m: MovieManifest, limits: SegmentLimits, mode: PlanMode = 'suggest'): PlanCheck {
  const errors: string[] = [], warnings: string[] = [];
  const o = raw as { lore?: unknown; segments?: unknown } | null;
  if (!o || typeof o !== 'object') return { errors: ['The plan is not an object.'], warnings };
  if (typeof o.lore !== 'string' || o.lore.length > MOVIE_LIMITS.text) errors.push('"lore" must be text.');
  if (!Array.isArray(o.segments) || !o.segments.length) return { errors: [...errors, '"segments" must be a non-empty list.'], warnings };
  if (o.segments.length > SEGMENT_MAX) return { errors: [...errors, `At most ${SEGMENT_MAX} segments are supported.`], warnings };
  const scenes = segs(m);
  if (mode === 'write' && o.segments.length !== scenes.length) return { errors: [...errors, `The plan has ${o.segments.length} segments for ${scenes.length} scenes.`], warnings };
  const step = limits.step ?? 0.1, eps = 1e-9;
  const segments: PlannedSegment[] = [];
  o.segments.forEach((s: Record<string, unknown>, n) => {
    const at = `Segment ${n + 1}`;
    if (!s || typeof s !== 'object') { errors.push(`${at} is not an object.`); return; }
    const str = (k: string, max: number, required: boolean) => {
      const v = s[k];
      if (v === undefined && !required) return undefined;
      if (typeof v !== 'string' || (required && !clean(v)) || v.length > max) { errors.push(`${at}: "${k}" must be text up to ${max} characters.`); return undefined; }
      return clean(v);
    };
    const title = str('title', 200, true), prompt = str('prompt', promptLimit().maxChars, true), entry = str('entry', 2000, false), exit = str('exit', 2000, false);
    // Writing keeps the user's lengths and continuity; suggesting validates the planner's.
    let seconds = mode === 'write' ? scenes[n].seconds ?? limits.min : s.seconds;
    // A transition word ("seamless" | "cut" | "blend", the stepped outline's form) wins over "continuous"; the user's own scenes keep theirs.
    const tr = s.transition;
    if (mode === 'suggest' && tr !== undefined && tr !== 'seamless' && tr !== 'cut' && tr !== 'blend') errors.push(`${at}: "transition" must be seamless, cut or blend.`);
    const continuous = mode === 'write' ? !!scenes[n].continuous && n > 0 : tr === undefined ? s.continuous : tr === 'seamless' && n > 0;
    const blendIn = mode === 'write' ? (n > 0 && !scenes[n].continuous ? scenes[n].blend : undefined)
      : tr === 'blend' && n > 0 ? Math.min(BLEND_LIMITS[1], Math.max(BLEND_LIMITS[0], typeof s.blend === 'number' && Number.isFinite(s.blend) ? s.blend : 1)) : undefined;
    if (typeof seconds !== 'number' || !Number.isFinite(seconds)) errors.push(`${at}: "seconds" must be a number.`);
    else if (mode === 'suggest') {
      // A length the model got slightly wrong is put on the model's grid (and said so) instead of throwing the whole plan away.
      const snapped = Math.round(Math.min(limits.max, Math.max(limits.min, limits.min + Math.round((seconds - limits.min) / step) * step)) * 1000) / 1000;
      if (Math.abs(snapped - seconds) > eps) { warnings.push(`${at}: ${seconds} s became ${snapped} s (MiniMax H3 takes ${limits.min}–${limits.max} s in ${step} s steps).`); seconds = snapped; }
    }
    if (typeof continuous !== 'boolean') errors.push(`${at}: "continuous" must be true or false.`);
    else if (continuous && n === 0) errors.push('Segment 1 cannot continue a previous shot.');
    const dialogue: MovieDialogue[] = [];
    if (s.dialogue !== undefined) {
      if (!Array.isArray(s.dialogue) || s.dialogue.length > MOVIE_LIMITS.dialogue) errors.push(`${at}: "dialogue" must be a list of at most ${MOVIE_LIMITS.dialogue} lines.`);
      else for (const d of s.dialogue as Record<string, unknown>[]) {
        if (typeof d?.speaker !== 'string' || !clean(d.speaker) || d.speaker.length > 80) errors.push(`${at}: every dialogue line needs a speaker name up to 80 characters.`);
        else if (typeof d.line !== 'string' || !clean(d.line) || d.line.length > 1000) errors.push(`${at}: a dialogue line must be 1–1000 characters.`);
        else if (d.delivery !== undefined && (typeof d.delivery !== 'string' || d.delivery.length > 200)) errors.push(`${at}: "delivery" must be text up to 200 characters.`);
        else {
          if (prompt && !prompt.toLowerCase().includes(clean(d.speaker).toLowerCase())) warnings.push(`${at}: ${clean(d.speaker)} speaks but the prompt does not name them.`);
          dialogue.push({ speaker: clean(d.speaker), line: clean(d.line),
            ...(typeof d.characterId === 'string' ? { characterId: d.characterId } : {}),
            ...(typeof d.language === 'string' && /^[A-Za-z][A-Za-z -]{0,39}$/.test(d.language) ? { language: d.language } : {}),
            ...(d.voiceover === true ? { voiceover: true as const } : {}), ...(d.delivery ? { delivery: clean(d.delivery as string) } : {}) });
        }
      }
    }
    const roster = m.cast?.length ? m.cast : m.characters ?? [];
    const activeCast = s.activeCast;
    if (activeCast !== undefined && (!Array.isArray(activeCast) || activeCast.length > 32 ||
      new Set(activeCast).size !== activeCast.length || activeCast.some(id => !roster.some(person => person.id === id)))) {
      errors.push(`${at}: activeCast contains an unknown or duplicate identity.`);
    }
    const badSpeaker = dialogue.some(line => line.characterId && !roster.some(person => person.id === line.characterId));
    if (badSpeaker) errors.push(`${at}: dialogue names an unknown permanent speaker identity.`);
    // Placement of pool media (suggest only): known ids and roles; frames only from pictures; references win over frames (H3 cannot mix them).
    const inputs: PlannedInput[] = [];
    const fixed = new Set((m.media ?? []).filter(x => placedByUser(m, x.path).length).map(x => x.path));
    if (mode === 'suggest' && s.inputs !== undefined) {
      if (!Array.isArray(s.inputs) || s.inputs.length > MOVIE_LIMITS.sceneRefs) errors.push(`${at}: "inputs" must be a list of at most ${MOVIE_LIMITS.sceneRefs}.`);
      else for (const x of s.inputs as Record<string, unknown>[]) {
        const k = typeof x?.media === 'string' ? /^m(\d+)$/.exec(x.media) : null, idx = k ? Number(k[1]) - 1 : -1, item = (m.media ?? [])[idx];
        if (!item) errors.push(`${at}: "inputs" names an unknown medium ${String(x?.media)}.`);
        else if (!['reference', 'first', 'last'].includes(x.role as string)) errors.push(`${at}: an input role must be reference, first or last.`);
        else if (fixed.has(item.path)) continue; // placed by the user: that stays, the plan's placement is not taken (nothing to report)
        else if (x.role !== 'reference' && item.media !== 'image') warnings.push(`${at}: ${fileName(item.path)} is not a picture, so it is used as a reference instead of a frame.`), inputs.push({ media: item.path, role: 'reference' });
        else if (!inputs.some(i => i.media === item.path)) inputs.push({ media: item.path, role: x.role as PlannedInput['role'] });
      }
      // A medium kept in every scene makes every scene a reference scene: frames become references too.
      const ltx = !!familyAt(m, n);
      if (ltx && inputs.some(i => i.role === 'reference')) {
        warnings.push(`${at}: LTX shows a placed picture instead of taking a likeness from it, so ${inputs.filter(i => i.role === 'reference').map(i => fileName(i.media)).join(', ')} is not used as a reference; set keyframes in the scene's Inputs.`);
        inputs.splice(0, inputs.length, ...inputs.filter(i => i.role !== 'reference'));
      }
      if (!ltx && ((m.media ?? []).some(x => x.everywhere) || m.refmods?.length)) for (const i of inputs) i.role = 'reference';
      const bound = !ltx && hasMovieCast(m) && !songMode(m);
      if (bound && inputs.some(i => i.role !== 'reference')) {
        errors.push(`${at}: use the reference role for cast-bound H3 media.`);
      }
      if (bound && new Set([...(scenes[n]?.inputs?.refs ?? []).map(ref => ref.path), ...inputs.map(ref => ref.media)]).size > MOVIE_LIMITS.sceneRefs) {
        errors.push(`${at}: the proposed and existing reference tiles exceed the movie's storage limit. Review the placements.`);
      }
      if (inputs.some(i => i.role === 'reference') && inputs.some(i => i.role !== 'reference')) {
        warnings.push(`${at}: references and frames cannot be combined on MiniMax H3; the frames are used as references.`);
        for (const i of inputs) i.role = 'reference';
      }
    }
    if (title && prompt && typeof seconds === 'number' && typeof continuous === 'boolean')
      segments.push({ title, prompt, seconds, continuous, ...(blendIn && !continuous ? { blend: blendIn } : {}), ...(entry ? { entry } : {}), ...(exit ? { exit } : {}), dialogue, ...(Array.isArray(activeCast) ? { activeCast } : {}), ...(inputs.length ? { inputs } : {}) });
  });
  if (errors.length) return { errors, warnings };
  if (mode === 'suggest') {
    // Placing the user's media must not depend on the model answering the optional "inputs" field: every medium the plan left out is
    // placed by DEAS as a reference in each scene that has no frames, within MiniMax H3's reference counts (the media are the film's
    // people, places and sound unless the plan says where they belong).
    const used = new Set(segments.flatMap(x => x.inputs ?? []).map(i => i.media));
    // Media the user placed are binding: only media left on Auto are placed by the plan or by this fallback.
    const unused = (m.media ?? []).map(x => x.path).filter(p => !placedByUser(m, p).length && !used.has(p));
    if (unused.length && segments.length) {
      const placedEverywhere: string[] = [];
      for (const path of hasMovieCast(m) && !m.render?.family && !songMode(m) ? [] : unused) {
        let placed = false;
        for (const [k, seg] of segments.entries()) {
          if (familyAt(m, k)) continue; // a reference in an LTX scene would be shown, not followed
          const list = seg.inputs ?? [];
          if (list.some(i => i.role !== 'reference')) continue;
          const next = [...list, { media: path, role: 'reference' as const }];
          if (!withinH3References(next.map(i => mediumAt(m, i.media)?.media))) continue;
          seg.inputs = next; placed = true;
        }
        if (placed) placedEverywhere.push(path);
      }
      if (placedEverywhere.length) warnings.push(`The plan did not say where ${placedEverywhere.map(fileName).join(', ')} belong${placedEverywhere.length > 1 ? '' : 's'}; DEAS put ${placedEverywhere.length > 1 ? 'them' : 'it'} into every scene as a reference.`);
      const left = unused.filter(p => !placedEverywhere.includes(p));
      if (left.length) warnings.push(`Not placed in any scene: ${left.map(fileName).join(', ')} (${segments.some((_, k) => familyAt(m, k)) ? 'LTX scenes take pictures only where you or the plan put them as a frame or keyframe' : hasMovieCast(m) ? 'assign these tiles to their intended scenes' : 'no scene had room for another reference'}).`);
    }
    const kept = scenes.filter(i => i.inputs).length;
    if (segments.length < kept) warnings.push(`The plan has ${segments.length} scenes but ${kept} of yours have inputs; those are kept after the plan's scenes.`);
  }
  const mu = mode === 'suggest' ? checkMusic((o as { music?: unknown }).music, m, warnings) : {};
  return { plan: { lore: clean(o.lore as string), segments, ...mu }, errors, warnings };
}
/** The music part of an answer: usable style, lyrics (only when asked for) and a whole tempo inside ACE-Step's bounds; anything else is a warning, never an error. */
function checkMusic(mu: unknown, m: MovieManifest, warnings: string[]): Pick<StoryPlan, 'music' | 'musicLyrics' | 'musicBpm'> {
  // A film without music (*Add music to the film* off) takes no music from an answer.
  if (mu === undefined || !musicOn(m)) return {};
  const v = mu as { style?: unknown; lyrics?: unknown; bpm?: unknown } | null;
  if (!v || typeof v !== 'object') { warnings.push('"music" is not an object; the music is left as it is.'); return {}; }
  const out: Pick<StoryPlan, 'music' | 'musicLyrics' | 'musicBpm'> = {};
  if (v.style !== undefined) {
    if (typeof v.style !== 'string' || v.style.length > 2000) warnings.push('"music.style" is not usable text; the music is left as it is.');
    else if (clean(v.style)) out.music = clean(v.style);
  }
  if (v.lyrics !== undefined && musicItem(m)?.vocals) {
    if (typeof v.lyrics !== 'string' || v.lyrics.length > MUSIC_TEXT_LIMITS.lyrics) warnings.push(`"music.lyrics" must be text up to ${MUSIC_TEXT_LIMITS.lyrics} characters; no lyrics were taken.`);
    else if (v.lyrics.trim()) out.musicLyrics = v.lyrics.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, '').trim();
  }
  if (v.bpm !== undefined) {
    const [lo, hi] = MUSIC_TEXT_LIMITS.bpm;
    if (typeof v.bpm !== 'number' || !Number.isFinite(v.bpm) || v.bpm < lo || v.bpm > hi) warnings.push(`"music.bpm" must be a tempo of ${lo}–${hi}; it was not taken.`);
    else out.musicBpm = Math.round(v.bpm);
  }
  return out;
}
/** A music-only request (the music card's *Write with the planner*): the story, the scenes' text and the music settings — no media, no files. */
export function musicRequest(m: MovieManifest): { system: string; user: string; disclosure: { scenes: number; storyCharacters: number; inputsNotSent: number } } {
  const brief = m.items.find(i => i.id === 'brief'), story = m.items.find(i => i.kind === 'story'), scenes = segs(m);
  const system = ['You are a film composer. Answer with one JSON object only, no prose and no code fence.', `Schema: {"music": ${musicSchema(m)}}.`, ...musicInstructions(m)].join('\n');
  const user = [`Title: ${m.title}`, '', 'Story:', brief?.text ?? '', ...(story?.text.trim() ? ['', 'Story bible:', story.text.trim().slice(0, 3000)] : []),
    // Scene texts can be long (up to H3's prompt length each): the composer gets the start of each, enough for mood and events.
    ...(scenes.length ? ['', 'Scenes:', ...scenes.map((i, n) => { const text = i.text.trim() || i.title.trim() || '(no description yet)'; return `${n + 1}. ${i.seconds ?? 0}s — ${text.length > 400 ? `${text.slice(0, 399).trimEnd()}…` : text}`; })] : [])].join('\n');
  return { system, user, disclosure: { scenes: scenes.length, storyCharacters: (brief?.text ?? '').length, inputsNotSent: (m.media ?? []).length } };
}
export interface MusicCheck { music?: Pick<StoryPlan, 'music' | 'musicLyrics' | 'musicBpm'>; errors: string[]; warnings: string[] }
/** Parses a music-only answer; an answer with nothing usable is an error (nothing changes). */
export function parseMusicAnswer(answer: string, m: MovieManifest): MusicCheck {
  const warnings: string[] = [];
  let raw: unknown;
  try { raw = extractJson(answer); } catch (e) { return { errors: [e instanceof Error ? e.message : String(e)], warnings }; }
  const music = checkMusic((raw as { music?: unknown } | null)?.music, m, warnings);
  return Object.keys(music).length ? { music, errors: [], warnings } : { errors: ['The answer has no usable music.', ...warnings], warnings: [] };
}
/** Applies a music suggestion: only empty fields are filled (style, lyrics, tempo), unless `replace` — what the user wrote stays otherwise. */
export function applyMusic(m: MovieManifest, mu: Pick<StoryPlan, 'music' | 'musicLyrics' | 'musicBpm'>, replace = false): MovieManifest {
  let next = m;
  let item = musicItem(next);
  if (!item) { next = { ...next, items: [...next.items, newItem('music', 'music', 'Music', ['brief'])] }; item = musicItem(next)!; }
  const patch: Partial<MovieItem> = {};
  if (mu.music && (replace || (!item.file && !item.text.trim()))) patch.text = mu.music;
  if (mu.musicLyrics && item.vocals && (replace || !item.lyrics?.trim())) patch.lyrics = mu.musicLyrics;
  if (mu.musicBpm && (replace || !item.bpm)) patch.bpm = mu.musicBpm;
  // A planner text is not the preset's text any more: the preset mark goes when the style changes.
  if (patch.text !== undefined && patch.text !== item.text) patch.preset = undefined;
  return Object.keys(patch).length ? reviseItem(next, item.id, patch, true) : next;
}
/** What applying would set in the music, field by field: `set` (filled), `kept` (the user's own stays), `none` (nothing suggested). */
export function musicDiff(m: MovieManifest, mu: Pick<StoryPlan, 'music' | 'musicLyrics' | 'musicBpm'>, replace = false): { style: 'set' | 'kept' | 'none'; lyrics: 'set' | 'kept' | 'none'; bpm: 'set' | 'kept' | 'none' } {
  const item = musicItem(m);
  return {
    style: !mu.music ? 'none' : replace || (!item?.file && !item?.text.trim()) ? 'set' : 'kept',
    lyrics: !mu.musicLyrics ? 'none' : item?.vocals && (replace || !item.lyrics?.trim()) ? 'set' : 'kept',
    bpm: !mu.musicBpm ? 'none' : replace || !item?.bpm ? 'set' : 'kept',
  };
}
/** Text + JSON in one step; throws the extraction error, returns the check otherwise. */
export const parsePlannerAnswer = (answer: string, m: MovieManifest, limits: SegmentLimits, mode: PlanMode = 'suggest'): PlanCheck => {
  try { return checkPlan(extractJson(answer), m, limits, mode); } catch (e) { return { errors: [e instanceof Error ? e.message : String(e)], warnings: [] }; }
};

/** The pool medium a plan means, or undefined when it is no longer in the pool. */
export const mediumAt = (m: MovieManifest, path: string) => (m.media ?? []).find(x => x.path === path);
/** Media a plan places that are no longer in the pool, with the scenes (1-based) planned with them. */
export function goneMedia(m: MovieManifest, segments: readonly Pick<PlannedSegment, 'inputs'>[]): { path: string; scenes: number[] }[] {
  const out = new Map<string, number[]>();
  segments.forEach((s, n) => { for (const i of s.inputs ?? []) if (!mediumAt(m, i.media)) out.set(i.media, [...out.get(i.media) ?? [], n + 1]); });
  return [...out].map(([path, scenes]) => ({ path, scenes }));
}
/**
 * A plan as it was stored up to 0.4.32, when a planned medium was its position in the pool. `m` is the movie stored with it. A position
 * without a medium becomes the name the planner used (`m3`), so that it is reported as missing instead of guessed.
 */
export function planWithPaths(plan: StoryPlan, m: MovieManifest): StoryPlan {
  const old = (i: { media: unknown }) => typeof i.media === 'number';
  if (!plan.segments.some(s => s.inputs?.some(old))) return plan;
  return { ...plan, segments: plan.segments.map(s => s.inputs?.some(old) ? { ...s, inputs: s.inputs.map(i => old(i) ? { ...i, media: (m.media ?? [])[Number(i.media)]?.path ?? `m${Number(i.media) + 1}` } : i) } : s) };
}
/** The scene inputs a placement gives, built from the pool (a reference carries the medium's note as its description). */
export function plannedInputs(m: MovieManifest, list: readonly PlannedInput[] | undefined): SceneInputs | undefined {
  const placed = (list ?? []).flatMap(i => { const x = mediumAt(m, i.media); return x ? [{ role: i.role, x }] : []; });
  // A placed reference carries the medium's Director options (label, what to take, which characters) like one placed by hand.
  const refs = placed.filter(i => i.role === 'reference').map(i => mediaRef(i.x));
  const frame = (role: 'first' | 'last') => { const i = placed.find(i => i.role === role && i.x.media === 'image'); return i ? { path: i.x.path, media: 'image' as const } : undefined; };
  const out: SceneInputs = refs.length ? { refs } : { ...(frame('first') ? { first: frame('first') } : {}), ...(frame('last') ? { last: frame('last') } : {}) };
  return Object.keys(out).length ? out : undefined;
}
function mergeInputs(own: SceneInputs | undefined, placed: SceneInputs | undefined, preserve = false): SceneInputs | undefined {
  if (!placed) return own;
  if (!own) return placed;
  if (own.first || own.last) return own;
  // Frames cannot stand beside RefMods: there a placed frame becomes a reference.
  const more: SceneRef[] = placed.refs ?? (own.refmods?.length ? [placed.first, placed.last].flatMap(f => f ? [{ path: f.path, media: f.media, mediaMode: 'video' as const, second: 0, strength: 1 }] : []) : []);
  if (!more.length) return own;
  const refs = [...(own.refs ?? [])];
  for (const r of more) if (!refs.some(x => x.path === r.path) && (preserve || withinH3References([...refs, r].map(x => x.media)))) refs.push(r);
  return { ...own, refs };
}
const segmentPatch = (s: PlannedSegment, storyId: string) => ({
  title: s.title, text: s.prompt, seconds: s.seconds, continuous: s.continuous, blend: s.continuous ? undefined : s.blend, deps: [storyId],
  dialogue: s.dialogue, activeCast: s.activeCast, directorIssue: s.directorIssue, entry: s.entry ?? '', exit: s.exit ?? '', forged: s.forged ? true as const : undefined, draft: s.forged ? s.draft : undefined, forgedFrom: s.forged ? s.forgedFrom : undefined,
});
/** How a plan is applied: made scenes are left alone unless `rewriteMade` (the proposal's *Also rewrite made scenes*). */
/**
 * `replan`: a suggested plan — media the previous plan placed (`placedBy: 'plan'`) leave the scenes it may change and are placed anew.
 * `rePlaceMine`: with `replan`, the user's own placements in those scenes are given back to the planner too (made/locked scenes keep theirs).
 * `order`: the outline's scenes were added, removed or moved, so its scenes do not land by position; the movie's scenes are arranged first.
 */
export interface ApplyOptions { rewriteMade?: boolean; replan?: boolean; rePlaceMine?: boolean; order?: SceneOrder }
/** The movie without the previous plan's media placements in the scenes a new suggested plan may change (made/locked scenes keep theirs). */
function strippedInputs(m: MovieManifest, i: MovieItem, o: ApplyOptions): SceneInputs | undefined {
  if (!o.replan || !i.inputs || untouched(i, o)) return i.inputs;
  const planned = new Set((m.media ?? []).filter(x => o.rePlaceMine || x.placedBy === 'plan').map(x => x.path));
  if (!planned.size) return i.inputs;
  const v = i.inputs, keep = (p?: { path: string }) => !!p && !planned.has(p.path);
  const refs = (v.refs ?? []).filter(r => !!sceneFamily(m, i) || !planned.has(r.path)); // LTX keyframes are only ever the user's
  const inputs: SceneInputs = { ...(keep(v.first) ? { first: v.first } : {}), ...(keep(v.last) ? { last: v.last } : {}), ...(keep(v.source) ? { source: v.source, ...(v.sourceStrength !== undefined ? { sourceStrength: v.sourceStrength } : {}) } : {}), ...(refs.length ? { refs } : {}), ...(v.refmods?.length ? { refmods: v.refmods } : {}) };
  return Object.keys(inputs).length ? inputs : undefined;
}
/** The movie as a suggested plan sees it: its scenes in the plan's order, the placements it may redo taken out (what the planner reads and is checked against). */
export function withoutPlanPlacements(given: MovieManifest, o: ApplyOptions): MovieManifest {
  const m = o.order && !segs(given).some(hasAuthoredDialogue) ? arrangeScenes(given, o.order) : given;
  if (!o.replan) return m;
  return { ...m, items: m.items.map(i => i.kind !== 'segment' ? i : (({ inputs: _x, ...rest }) => { const inputs = strippedInputs(m, i, o); return inputs ? { ...rest, inputs } : rest; })(i)) };
}
/** A scene the plan does not change: locked, or made while made scenes are kept. */
const untouched = (i: MovieItem, o: ApplyOptions) => protectsScene(i) || (!o.rewriteMade && i.state === 'done');
/** Scenes a suggestion may not drop: untouched ones and ones holding the user's media. */
const keeps = (i: MovieItem, o: ApplyOptions = {}) => untouched(i, o) || !!i.inputs;
/** The plan on the scenes it lands on (paired by position): next to a scene with an LTX model a seamless join is a cut, as applying it makes it. */
export function fitPlan(m: MovieManifest, plan: StoryPlan): StoryPlan {
  if (!m.render?.family && !segs(m).some(i => i.family)) return plan;
  return { ...plan, segments: plan.segments.map((s, n) => s.continuous && (familyAt(m, n) || (n > 0 && familyAt(m, n - 1))) ? { ...s, continuous: false } : s) };
}
export interface PlanDiff { story: 'new' | 'changed' | 'same' | 'locked'; music: 'none' | 'set' | 'kept'; added: number; changed: string[]; unchanged: string[]; lockedKept: string[]; removed: string[]; staleAfter: string[] }
/** What applying the plan would do, for approval before anything is touched. Segments pair with existing ones by position. */
export function planDiff(given: MovieManifest, raw: StoryPlan, o: ApplyOptions = {}): PlanDiff {
  const m = withoutPlanPlacements(given, o), plan = fitPlan(m, raw);
  const story = m.items.find(i => i.kind === 'story');
  const old = segs(m), had = new Map(given.items.map(i => [i.id, i]));
  const musicItem = m.items.find(i => i.kind === 'music');
  const out: PlanDiff = { story: !story ? 'new' : story.locked ? 'locked' : story.text === plan.lore ? 'same' : 'changed', music: !plan.music ? 'none' : musicItem?.file || musicItem?.text.trim() ? 'kept' : 'set', added: 0, changed: [], unchanged: [], lockedKept: [], removed: [], staleAfter: [] };
  plan.segments.forEach((s, n) => {
    const cur = old[n];
    if (!cur || !had.has(cur.id)) { out.added++; return; }
    if (untouched(cur, o)) { out.lockedKept.push(cur.id); return; }
    const p = segmentPatch(s, story?.id ?? 'story');
    const same = (Object.keys(p) as (keyof typeof p)[]).every(k => JSON.stringify(p[k]) === JSON.stringify(cur[k] ?? (k === 'entry' || k === 'exit' ? '' : undefined)));
    (same ? out.unchanged : out.changed).push(cur.id);
  });
  for (const cur of old.slice(plan.segments.length)) (keeps(cur, o) ? out.lockedKept : out.removed).push(cur.id);
  // Scenes that left with their outline scene.
  out.removed.push(...segs(given).filter(i => !m.items.some(x => x.id === i.id)).map(i => i.id));
  const touched = new Set([...out.changed, ...out.removed]);
  const stale = new Set<string>();
  for (const id of touched) for (const d of downstream(m, id)) if (!touched.has(d)) stale.add(d);
  // A new order can outdate made items on its own (the joined film, music slices).
  if (o.order) for (const i of m.items) if (i.state !== 'done' && !touched.has(i.id)) stale.add(i.id);
  out.staleAfter = [...stale].filter(id => had.get(id)?.state === 'done');
  return out;
}

/** One scene of the proposal as it would end up: `new`, `changed` (with what it was), `same`, or `kept` (a made scene the plan leaves alone — the scene as it is, plus the plan's suggestion). */
export interface PlanRow { n: number; status: 'new' | 'changed' | 'same' | 'kept'; id?: string; /** The scene's own model family when it is not MiniMax H3. */ family?: MovieItem['family']; planned: PlannedSegment; current?: { title: string; text: string; seconds?: number; continuous?: boolean; entry?: string; exit?: string; dialogue?: MovieDialogue[] } }
/** The proposal scene by scene, in the order the film would have them, plus the scenes that would be removed and the ones kept after the plan's scenes. */
export function planRows(given: MovieManifest, raw: StoryPlan, o: ApplyOptions = {}): { rows: PlanRow[]; removed: { id: string; title: string }[]; keptAfter: { id: string; title: string }[] } {
  const m = withoutPlanPlacements(given, o), plan = fitPlan(m, raw), d = planDiff(given, plan, o), old = segs(m);
  const snap = (i: MovieItem) => ({ title: i.title, text: i.text, seconds: i.seconds, continuous: i.continuous, entry: i.entry, exit: i.exit, dialogue: i.dialogue });
  const rows: PlanRow[] = plan.segments.map((planned, n) => {
    const cur = old[n], family = familyAt(m, n) ? { family: familyAt(m, n) } : {};
    if (!cur || !given.items.some(i => i.id === cur.id)) return { n: n + 1, status: 'new', planned, ...family };
    const status = d.lockedKept.includes(cur.id) ? 'kept' : d.changed.includes(cur.id) ? 'changed' : 'same';
    return { n: n + 1, status, id: cur.id, planned, current: snap(cur), ...family };
  });
  const after = old.slice(plan.segments.length);
  return {
    rows,
    removed: segs(given).filter(i => d.removed.includes(i.id)).map(i => ({ id: i.id, title: i.title })),
    keptAfter: after.filter(i => d.lockedKept.includes(i.id)).map(i => ({ id: i.id, title: i.title })),
  };
}
/**
 * Applies an approved plan: the story item carries the lore, scenes take the plan's text by position (locked scenes and a locked story
 * are kept; a scene's inputs are never touched), surplus scenes without inputs are removed, and the final film depends on every scene.
 * Changed items get a new revision; everything built from them is marked stale.
 */
export function applyPlan(m: MovieManifest, raw: StoryPlan, o: ApplyOptions = {}): MovieManifest {
  if (o.order) {
    if (segs(m).some(hasAuthoredDialogue)) return m;
    return applyPlan(arrangeScenes(m, o.order), raw, { ...o, order: undefined });
  }
  const plan = fitPlan(m, raw);
  let next = m;
  let story = next.items.find(i => i.kind === 'story');
  if (!story) {
    next = { ...next, items: [...next.items, newItem('story', 'story', 'Story', ['brief'], plan.lore)] };
    story = next.items.find(i => i.kind === 'story')!;
  } else if (!story.locked) next = reviseItem(next, story.id, { text: plan.lore, deps: ['brief'] });
  const storyId = story.id;
  const old = segs(next);
  const used = new Set(next.items.map(i => i.id));
  plan.segments.forEach((s, n) => {
    const cur = old[n];
    // A scene keeps its own inputs; the plan's placements are added to them (references next to references, within H3's counts —
    // never next to frames), and an empty scene simply takes them.
    const planned = plannedInputs(next, s.inputs);
    // An LTX reference is a keyframe, not a likeness: references planned for such a scene are left out.
    const placed = (cur ? sceneFamily(next, cur) : next.render?.family) && planned?.refs ? (({ refs: _r, ...frames }) => Object.keys(frames).length ? frames : undefined)(planned) : planned;
    if (cur) { if (!untouched(cur, o)) { const merged = mergeInputs(strippedInputs(m, cur, o), placed, hasMovieCast(m) && !sceneFamily(m, cur)); next = reviseItem(next, cur.id, { ...segmentPatch(s, storyId), ...(merged ? { inputs: merged } : {}) }); } return; }
    let k = n + 1; while (used.has(`seg-${k}`)) k++;
    const id = `seg-${k}`; used.add(id);
    const p = segmentPatch(s, storyId);
    const scene = { ...newItem(id, 'segment', p.title, p.deps, p.text, { seconds: p.seconds, continuous: p.continuous }), dialogue: p.dialogue, ...(p.activeCast ? { activeCast: p.activeCast } : {}), ...(p.directorIssue ? { directorIssue: p.directorIssue } : {}), entry: p.entry, exit: p.exit, ...(p.blend ? { blend: p.blend } : {}), ...(p.forged ? { forged: true as const, ...(p.draft !== undefined ? { draft: p.draft, forgedFrom: p.forgedFrom } : {}) } : {}), ...(placed ? { inputs: placed } : {}) };
    const f = next.items.findIndex(i => i.id === 'final');
    next = { ...next, items: f >= 0 ? [...next.items.slice(0, f), scene, ...next.items.slice(f)] : [...next.items, scene] };
  });
  const surplus = new Set(old.slice(plan.segments.length).filter(i => !keeps({ ...i, inputs: strippedInputs(m, i, o) }, o)).map(i => i.id));
  if (surplus.size) {
    const stale = new Set([...surplus].flatMap(id => downstream(next, id)));
    next = { ...next, items: next.items.filter(i => !surplus.has(i.id)).map(i => ({ ...i, deps: i.deps.filter(d => !surplus.has(d)), ...(stale.has(i.id) && i.state === 'done' ? { state: 'stale' as const } : {}) })) };
  }
  const all = segs(next).map(i => i.id);
  const final = next.items.find(i => i.id === 'final');
  if (!final) next = { ...next, items: [...next.items, newItem('final', 'assemble', 'Film', all)] };
  else next = reviseItem(next, final.id, { deps: all }, true);
  // The music bed's style, lyrics (when asked for) and tempo — each only where the user has nothing of their own yet.
  if (plan.music || plan.musicLyrics || plan.musicBpm) {
    const before = next.items.find(i => i.kind === 'music');
    next = applyMusic(next, plan);
    // A new music item keeps its first text as revision 1 (as before), not as an edit of an empty one.
    if (!before) next = { ...next, items: next.items.map(i => i.kind === 'music' ? { ...i, revision: 1, revisions: [{ n: 1, text: i.text }] } : i) };
  }
  // What this plan placed is marked as the plan's, so the next suggested plan may place it again; the user's own placements stay binding.
  if (o.replan) {
    const placedNow = new Set(plan.segments.flatMap(x => x.inputs ?? []).map(i => i.media));
    const view = withoutPlanPlacements(m, o);
    if (next.media) next = { ...next, media: next.media.map(x => placedNow.has(x.path) && !placedByUser(view, x.path).length ? { ...x, placedBy: 'plan' as const } : x) };
  }
  next = cutForeignSeams(next);
  // Media kept in every scene go into every scene the plan made or changed (made scenes stay as they are).
  next = ensureEverywhere(next, i => i.state !== 'done' && !protectsScene(i)).movie;
  const total = Math.round(segs(next).reduce((a, i) => a + (i.seconds ?? 0), 0) * 1000) / 1000;
  return staleMovedScenes(m, total > 0 ? { ...next, targetSeconds: total } : next);
}
export type { MovieItem };

// --- family data and actual durations ---------------------------------------------------------------------------------------------
import families from '../families/builtin.json' with { type: 'json' };

/** Movie Maker's segment limits for a video family, from family data (`video.segment`); undefined when the family declares none. `unverified` is carried through so the UI can say so. */
export function segmentLimits(familyId: string): (SegmentLimits & { unverified: boolean }) | undefined {
  const seg = (families as { id: string; video?: { segment?: { min: number; max: number; step?: number; overlap?: number; unverified?: boolean } } }[]).find(f => f.id === familyId)?.video?.segment;
  return seg ? { min: seg.min, max: seg.max, step: seg.step, overlap: seg.overlap, unverified: seg.unverified !== false } : undefined;
}
/**
 * Seconds MiniMax H3 will actually produce for a requested length (24 fps): a new take snaps up to 17k+5 frames
 * (`videoIntent.ts::videoFrames`), a continued segment's newly visible part to whole 17-frame steps
 * (`jobs_video.rs::continuation_extension`). The plan shows these instead of the requested seconds.
 */
export function h3ActualSeconds(seconds: number, continuous: boolean): number {
  const frames = continuous
    ? Math.max(1, Math.floor(seconds * 24 / 17 + 0.5)) * 17
    : (() => { const n = Math.max(5, Math.round(seconds * 24)); return n + (((5 - (n % 17)) % 17) + 17) % 17; })();
  return frames / 24;
}
/** Seconds a scene's own model produces: MiniMax H3 as above, LTX on its 8k+1 grid (`videoIntent.ts::videoFrames`), both at 24 fps. */
export const sceneActualSeconds = (scene: Pick<MovieItem, 'seconds' | 'family'>, continued: boolean): number =>
  scene.family ? Math.max(9, Math.round((scene.seconds ?? 0) * 24 / 8) * 8 + 1) / 24 : h3ActualSeconds(scene.seconds ?? 0, continued);
/** The same for a scene of a movie, whose default model may be LTX. A music video cuts each clip to its exact place in the song. */
export const actualSeconds = (m: MovieManifest, scene: MovieItem, continued: boolean): number => songMode(m) && !sceneFamily(m, scene) ? scene.seconds ?? 0 : sceneActualSeconds({ seconds: scene.seconds, family: sceneFamily(m, scene) }, continued);
/** Seconds without a line from which MiniMax H3 began to invent speech (measured 2027-01-02: 2.9 s in half of the takes, 1.8 s in one of nine, 1.5 s in none). */
const SILENT_SECONDS = 1.6;
/**
 * A MiniMax H3 scene that is clearly longer than its spoken lines: about how long they take (2.7 words a second, Chinese, Japanese and
 * Korean by the character) and a length that fits them. Undefined = fine, nothing is said, or not such a scene.
 */
export function dialogueRoom(m: MovieManifest, scene: MovieItem, continued: boolean): { spoken: number; fits: number } | undefined {
  const text = (scene.dialogue ?? []).map(d => d.line).join(' ');
  if (!text.trim() || songMode(m) || sceneFamily(m, scene)) return undefined;
  const cjk = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/gu;
  const words = text.replace(cjk, ' ').split(/\s+/).filter(w => /[\p{L}\p{N}]/u.test(w)).length;
  const spoken = words / 2.7 + (text.match(cjk)?.length ?? 0) / 5;
  if (actualSeconds(m, scene, continued) - spoken <= SILENT_SECONDS) return undefined;
  return { spoken: Math.round(spoken), fits: Math.max(2, Math.floor((spoken + 1) * 2) / 2) };
}
