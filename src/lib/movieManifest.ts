/**
 * Movie Maker manifest core (UX-22d0): the versioned, bounded record of a movie — inputs, authored stages, segment items and their
 * results — plus the pure rules on it: validation, downstream staleness with a bounded rerun plan, revisions that keep old results,
 * and exact segment-duration arithmetic. No UI, no persistence and no generation live here; a stage later becomes an ordinary intent.
 */
import { isSpeed } from './overdrive.ts';
import { isDialRows, DIAL_ROWS, type DialRow } from './dials.ts';

export const MOVIE_MANIFEST_VERSION = 1;
export const MOVIE_LIMITS = { items: 400, deps: 64, revisions: 20, text: 20000, id: 80, sceneRefs: 16, dialogue: 32, loras: 1024, media: 32, note: 2000, refmods: 8, refmodText: 2000 } as const;
export const LORA_STRENGTH = [-4, 4] as const;
/** Crossfade length of a *Blend* transition, seconds. */
export const BLEND_LIMITS = [0.25, 3] as const;
export const BLEND_DEFAULT = 0.75;

export type MovieItemKind = 'brief' | 'story' | 'voice' | 'music' | 'segment' | 'assemble' | 'score';
export type MovieItemState = 'planned' | 'done' | 'stale' | 'failed';
export const MOVIE_ITEM_KINDS: readonly MovieItemKind[] = ['brief', 'story', 'voice', 'music', 'segment', 'assemble', 'score'];
const states: readonly MovieItemState[] = ['planned', 'done', 'stale', 'failed'];

/** A finished result of one revision. `outputId` is the output identity the shared job path reported; the file itself is not copied here. */
export interface MovieResult { outputId: string; jobId?: string; seconds?: number; /** Scenes of a seamless chain: the Continuity session that holds the clip's checkpoint. */ session?: string }
export interface MovieRevision { n: number; text: string; result?: MovieResult }
/** Scene model families besides MiniMax H3 (the default, stored as absence). */
export const SCENE_FAMILIES = ['ltx-2', 'ltx-2.5'] as const;
export type SceneFamily = typeof SCENE_FAMILIES[number];
export const isSceneFamily = (x: unknown): x is SceneFamily => SCENE_FAMILIES.includes(x as SceneFamily);
/** The family a scene is made with when it is not MiniMax H3: its own model's, else the movie's default model's. */
export const sceneFamily = (m: MovieManifest, scene: Pick<MovieItem, 'model' | 'family'>): SceneFamily | undefined => scene.model ? scene.family : m.render?.family;
/** The same for the scene at position `n`, also for one a plan would add. */
export const familyAt = (m: MovieManifest, n: number): SceneFamily | undefined => sceneFamily(m, m.items.filter(i => i.kind === 'segment')[n] ?? {});
export interface MovieItem {
  fileStem?: string;
  id: string;
  kind: MovieItemKind;
  title: string;
  /** Items this one is built from; changing any of them makes this item stale. */
  deps: string[];
  state: MovieItemState;
  /** Locked content (approved identity, manual text) is never recomputed without an explicit approval. */
  locked?: boolean;
  /** Authored text of the current revision (prompt, lore, line, brief). */
  text: string;
  /** Revision number of `text`; revisions keep every earlier text and result. */
  revision: number;
  revisions: MovieRevision[];
  /** Segments only: seconds submitted and whether the shot continues the previous segment (true) or cuts (false). */
  seconds?: number;
  continuous?: boolean;
  /** Segments only: how the film goes into this scene when it is a cut — a crossfade of picture and sound of this many seconds (0.25–3); unset = hard cut. Never with `continuous` (seamless). */
  blend?: number;
  /** Scenes (segments) only: the scene's inputs — first/last frame, source clip and references with the full Director options (absolute paths; originals are never copied or changed). */
  inputs?: SceneInputs;
  /** Segments only: spoken lines by speaker name, and the scene state the shot starts from / leaves behind. */
  dialogue?: MovieDialogue[];
  /** Opt-in structured H3 dialogue. Older scenes keep their legacy prompt path. */
  scripted?: true;
  /** Optional edited shots within this segment, in playback order. */
  scriptShots?: MovieScriptShot[];
  /** Authored scenes only: the permanent cast identities this scene may use; unset = every cast member. */
  activeCast?: string[];
  /** A scene-level approval problem shown instead of the generic validation message. */
  directorIssue?: string;
  entry?: string;
  exit?: string;
  /** Segments only: this shot's own diffusion model (its file name as the model list shows it) and LoRAs for that model; unset = the movie's default model, no LoRAs. A continued shot inherits both from the first shot of its chain. */
  model?: string;
  /** Segments only: the family of `model` when it is not MiniMax H3 (always set together with it). An LTX scene is a take of its own: never `continuous`, and never continued. */
  family?: SceneFamily;
  loras?: MovieLora[];
  /** Segments only: this scene's own Dial Rack (MiniMax H3); unset = the movie's dials (`render.dials`), an empty list = none. A continued shot inherits its chain's first. */
  dials?: DialRow[];
  /** Segments only: this shot's own Steps/CFG (unset = the movie's values for the default model, or its own model's starting values). */
  sampling?: ShotSampling;
  /** Segments only: a made scene the user wants made again (the *Keep / Remake* switch under its card). It stays made — its clip is
   *  used until the new one exists — and *Make the movie* makes it again; the mark goes when a new clip is recorded. */
  remake?: true;
  /** Segments only: the text is a finished prompt written by the scene model's Prompt Forge writer (start/end states and spoken lines
   *  are already in it, so they are not added again when the scene is handed over). */
  forged?: true;
  /** Segments only, with `forged`: the scene's own text Prompt Forge wrote the prompt from, and a fingerprint of everything it was told (length, media, sung
   *  words, …). When that changed, the prompt is written again from `draft` before the scene is made. Both go when the prompt is edited by hand. */
  draft?: string;
  forgedFrom?: string;
  /** Segments only: `false` = nobody sings on camera in this scene of a music video (it gets no part of the song). */
  sings?: false;
  /** Music items only: the track (an absolute path picked or generated; the file itself is never copied or changed). */
  file?: string;
  /** Music items only: sung lyrics, ACE-Step's tempo and lyrics language, the preset the style came from, and `vocals` = a song with sung lyrics (off = instrumental music only; the lyrics are then kept but never sent). */
  lyrics?: string;
  /** The words of the chosen track with their times, `[mm:ss.xx] words` per line (a music video's scenes follow them). */
  timed?: string;
  /** Length of `file` in seconds, once it was read: a film with a track of the user's own is planned to it. */
  fileSeconds?: number;
  bpm?: number;
  language?: string;
  preset?: string;
  vocals?: boolean;
  /** Legacy (0.3.57 drafts): a separate track length. Ignored — the track is always as long as the film. */
  trackSeconds?: number;
  /** Music items only: the film gets music at all (*Add music to the film*). Absent = no music (default off). */
  enabled?: boolean;
  /** Score items only: how the music bed is mixed onto the joined film. */
  mix?: MovieMix;
}
/** `mix`: laid under the film's own sound; `h3-reference`: H3 makes each scene's sound after its part of the track; `song`: a music video — the scenes are made to the song and the film's sound is the song itself. */
export type MixMode = 'mix' | 'h3-reference' | 'song';
/** Music bed mix: level and fade apply to the music, `duckDb` is how far it is pushed down under the film's own sound (H3's speech). */
export interface MovieMix { mode: MixMode; levelDb: number; duckDb: number; fadeSeconds: number }
export const DEFAULT_MIX: MovieMix = { mode: 'mix', levelDb: -14, duckDb: 12, fadeSeconds: 2 };
export const MIX_LIMITS = { levelDb: [-40, 6], duckDb: [0, 30], fadeSeconds: [0, 10] } as const;
export interface MovieLora { name: string; strength: number; /** Words this LoRA needs in the prompt; they are added to every prompt made with it. */ trigger?: string }
export const LORA_TRIGGER_CHARS = 200;
export interface ShotSampling { steps?: number; cfg?: number }
/** Generation settings for the whole movie: `movie` = the movie's own (resolution choice, Steps/CFG of the default model, unset = that model's starting values); `generate` = Generate's own settings for the model. `model` is the default video model's file name. */
export interface MovieRender { source: 'movie' | 'generate'; model?: string; /** The family of the default `model` when it is not MiniMax H3 (always set together with it). */ family?: SceneFamily; resolution?: string; steps?: number; cfg?: number; /** Speed of the scenes (`overdrive.ts`); unset = the default of the scene's model. */ speed?: 'normal' | 'fast' | 'overdrive'; /** LoRAs of every scene made with the movie's own model family; a scene's own list comes on top. */ loras?: MovieLora[]; /** Dials every MiniMax H3 scene without its own list is made with. */ dials?: DialRow[] }
/** Generate's own bounds for Steps and CFG (Workbench `stepsField`/`cfgField`). */
export const SAMPLING_LIMITS = { steps: [1, 150], cfg: [0, 30] } as const;
export const MUSIC_TEXT_LIMITS = { lyrics: 4000, timed: 20000, language: 16, preset: 60, bpm: [10, 300], seconds: [1, 600] } as const;
export interface MovieDialogue { speaker: string; line: string; delivery?: string; id?: string; characterId?: string; language?: string; locked?: true; shotId?: string; voiceover?: boolean }
export interface MovieScriptShot { id: string; at: number; action: string; characters?: string[] }
export const MOVIE_SCRIPT_SHOTS = 32;
export const MOVIE_SCRIPT_END = 362 / 24;
export type SceneMediaKind = 'image' | 'video' | 'audio';
/** One file used as a frame or source: the path and what it is. */
export interface SceneMedia { path: string; media: SceneMediaKind }
/** A reference as Generate's References editor holds it (`VideoRef` without the webview URL and UI key). */
export interface SceneRef extends SceneMedia {
  mediaMode: 'video' | 'audio' | 'video_audio'; second: number; strength: number;
  trimStart?: number; trimEnd?: number; sourceDuration?: number;
  /** Forge role of an H3 video clip (REF2VA): whole-clip structure (default) or one movement done by `who`. */
  videoRole?: 'motion' | 'one_motion';
  label?: string; instructions?: string; who?: number[]; whoAxis?: 'y' | 'z' | 'none'; boxes?: { n: number; box: [number, number, number, number] }[];
  keep?: string; drop?: string; description?: string;
}
/** A scene's inputs, assigned like Generate assigns them (`videoRoles.ts`): frames, an optional source clip, references. */
/** A saved MiniMax H3 reference (`models/refmods`), as Generate's RefMods row holds it. `kinds`: what it holds, once the library was read. */
export interface SceneRefMod { name: string; strength: number; description: string; kinds?: string[] }
export interface SceneInputs { first?: SceneMedia; last?: SceneMedia; source?: SceneMedia; /** LTX: how closely the scene follows its source clip, 0–1 (unset = 1). */ sourceStrength?: number; refs?: SceneRef[]; /** MiniMax H3 only, never beside frames: saved references; `<RefMod n>` in the text counts this list. */ refmods?: SceneRefMod[] }
/** A file thrown into the movie before it is planned: the planner places it into scenes. `note` is the user's or the picture description's words. */
/** `role`/`label`: how the medium is used when it is put into scenes (reference by default; a Director label for reference pictures). Where it is used is read from the scenes' inputs. */
/** `placedBy: 'plan'`: the planner put it into its scenes, so a new suggested plan may place it again; without it, scenes holding it are the user's binding choice. */
/** `everywhere`: a reference the user keeps in every scene (e.g. the main character), added to new and planned scenes too. */
/** `instructions`/`who`/`whoAxis`/`boxes`: the Director options Prompt Forge gives a reference (what to take from it — required for *Custom* —, which characters and in which order); every scene reference of this medium gets them. */
export interface MovieMedia { path: string; sourceDuration?: number; characterId?: string; media: SceneMediaKind; note?: string; role?: MediaRole; label?: string; placedBy?: 'plan'; everywhere?: true; instructions?: string; who?: number[]; whoAxis?: 'y' | 'z' | 'none'; boxes?: { n: number; box: [number, number, number, number] }[] }
/** The Director options a medium hands to its scene references. */
export type MediaDirector = Pick<MovieMedia, 'label' | 'instructions' | 'who' | 'whoAxis' | 'boxes'>;
const DIRECTOR_KEYS = ['label', 'instructions', 'who', 'whoAxis', 'boxes'] as const;
/** The medium's Director options, only those that are set. */
export const mediaDirector = (x: MovieMedia | undefined): MediaDirector => Object.fromEntries(DIRECTOR_KEYS.flatMap(k => { const v = x?.[k]; return v === undefined || v === '' || (Array.isArray(v) && !v.length) ? [] : [[k, v]]; })) as MediaDirector;
/** A scene reference made from a pool medium: its Director options and its note as the description. */
export const mediaRef = (x: MovieMedia): SceneRef => ({ path: x.path, media: x.media, mediaMode: 'video', second: 0, strength: 1, ...mediaDirector(x), ...(x.note ? { description: x.note.slice(0, 4000) } : {}) });
/** How the planner reads a medium's Director options, e.g. ` [characters 1 + 2]`, ` [custom: her red coat]`. */
export function mediaRoleText(x: MovieMedia): string {
  const who = x.boxes?.length ? x.boxes.map(b => b.n) : x.who ?? (x.label?.startsWith('character-') ? [Number(x.label.slice(10))] : x.label?.startsWith('group-') ? [...x.label.slice(6)].map(Number) : []);
  const what = who.length ? `${who.length > 1 ? 'characters' : 'character'} ${who.join(' + ')}` : x.label && x.label !== 'custom' ? x.label.replace('-', ' ') : x.label === 'custom' ? 'custom' : '';
  const take = x.instructions?.trim() ? `${what ? ': ' : 'take: '}${x.instructions.trim().slice(0, 200)}` : '';
  return what || take ? ` [${what}${take}]` : '';
}
const peopleProblem = (r: { who?: unknown; whoAxis?: unknown; boxes?: unknown }): string | undefined => {
  const who = r.who as number[] | undefined, boxes = r.boxes as { n: number; box: number[] }[] | undefined;
  if (who !== undefined && (!Array.isArray(who) || who.length > 32 || who.some(n => !Number.isInteger(n) || n < 1 || n > 32))) return 'bad people';
  if (r.whoAxis !== undefined && !['y', 'z', 'none'].includes(r.whoAxis as string)) return 'bad people axis';
  if (boxes !== undefined && (!Array.isArray(boxes) || boxes.length > 32 || boxes.some(b => !b || !Number.isInteger(b.n) || b.n < 1 || b.n > 32 || !Array.isArray(b.box) || b.box.length !== 4 || b.box.some(c => !num(c, 0, 1))))) return 'bad people boxes';
  return undefined;
};
export type MediaRole = 'reference' | 'first' | 'last' | 'source';
export const MEDIA_ROLES: readonly MediaRole[] = ['reference', 'first', 'last', 'source'];
export interface MovieWanted { seconds?: number; scenes?: number }
export const WANTED_LIMITS = { seconds: 900, scenes: 60 } as const;
/** The wanted length/count, or why it is unusable. Mirrored by `movie_store.rs`. */
export function wantedProblem(x: unknown): string | undefined {
  if (!x || typeof x !== 'object' || Array.isArray(x)) return 'not an object';
  const v = x as MovieWanted;
  if (Object.keys(v).some(k => k !== 'seconds' && k !== 'scenes')) return 'unknown field';
  if (v.seconds !== undefined && !num(v.seconds, Number.MIN_VALUE, WANTED_LIMITS.seconds)) return 'bad seconds';
  if (v.scenes !== undefined && (!Number.isInteger(v.scenes) || v.scenes < 1 || v.scenes > WANTED_LIMITS.scenes)) return 'bad scene count';
  return undefined;
}
/** Sets (or clears, with undefined) what the plan is asked for; nothing goes stale — it only steers the next suggestion. */
export function setWanted(m: MovieManifest, patch: MovieWanted): MovieManifest {
  const next: MovieWanted = { ...m.wanted, ...patch };
  const clean = Object.fromEntries(Object.entries(next).filter(([, v]) => v !== undefined)) as MovieWanted;
  if (wantedProblem(clean)) throw new Error('This length or scene count cannot be used.');
  const { wanted: _w, ...rest } = m;
  return Object.keys(clean).length ? { ...rest, wanted: clean } : rest;
}
/** A character of the movie (cast catalog); `refmods` names the identity-owned RefMod bundles it carries. */
export interface MovieIdentity { id: string; name: string; refmods?: string[] }
export interface MovieManifest {
  filePattern?: string;
  version: typeof MOVIE_MANIFEST_VERSION;
  id: string;
  title: string;
  targetSeconds: number;
  aspect: string;
  /** The movie's media pool (the story's pictures, clips and sound, not yet placed); scenes hold their own inputs. */
  media?: MovieMedia[];
  /** The movie's cast: character identities with their identity-owned RefMods. */
  cast?: MovieIdentity[];
  /** Compatibility catalog in projects written before cast was canonical. */
  characters?: MovieIdentity[];
  /** Read-only library metadata for identity-owned bundles, never global placements. */
  identityRefmods?: SceneRefMod[];
  /** RefMods every MiniMax H3 scene gets behind its own (a scene with a first or last frame cannot take one). */
  refmods?: SceneRefMod[];
  /** Canvas and sampling for every shot (absent = the movie's own settings at the model's starting values). */
  render?: MovieRender;
  /** What *Suggest the plan* is asked for: total seconds and/or the number of scenes (absent = automatic). Only the user sets it. */
  wanted?: MovieWanted;
  items: MovieItem[];
}

/** Older projects may have both catalogs. Keep cast order and merge missing ownership only for matching identities. */
export function movieCast(m: Pick<MovieManifest, 'cast' | 'characters'>): MovieIdentity[] {
  if (!m.cast?.length) return m.characters ?? [];
  if (!m.characters?.length) return m.cast;
  if (m.cast.length !== m.characters.length) throw new Error('The saved cast and characters catalogs disagree. Review the character tiles.');
  const merged = m.cast.map(person => {
    const old = m.characters!.find(entry => entry.id === person.id);
    if (!old || old.name.trim() !== person.name.trim() || (old.refmods?.length && person.refmods?.length &&
      JSON.stringify([...old.refmods].sort()) !== JSON.stringify([...person.refmods].sort()))) {
      throw new Error('The saved cast and characters catalogs disagree. Review the character tiles.');
    }
    return person.refmods?.length ? person : { ...person, refmods: old.refmods };
  });
  const assigned = merged.flatMap(person => person.refmods ?? []);
  if (new Set(assigned).size !== assigned.length) throw new Error('An identity RefMod has several owners. Review the character tiles.');
  return merged;
}
export const hasMovieCast = (m: Pick<MovieManifest, 'cast' | 'characters'>) => !!(m.cast?.length || m.characters?.length);
/** Whether a scene has authored dialogue: scripted, or a locked line. */
export const hasAuthoredDialogue = (scene: MovieItem) => !!(scene.scripted || scene.dialogue?.some(line => line.locked));
/** Whether a scene protects a cast identity: it is authored and lists that identity as active. */
export const protectsScene = (m: MovieManifest, scene: MovieItem, identityId: string) =>
  scene.kind === 'segment' && scene.scripted === true && (scene.activeCast ?? m.cast?.map(person => person.id) ?? []).includes(identityId);

const idOk = (s: unknown): s is string => typeof s === 'string' && new RegExp(`^[A-Za-z0-9_-]{1,${MOVIE_LIMITS.id}}$`).test(s);
const textOk = (s: unknown): s is string => typeof s === 'string' && s.length <= MOVIE_LIMITS.text;

/** A LoRA list: named once each, with a finite strength within the limits. */
const lorasOk = (v: unknown): v is MovieLora[] => Array.isArray(v) && v.length <= MOVIE_LIMITS.loras && !v.some((l: MovieLora) => !l || typeof l.name !== 'string' || l.name.length < 1 || l.name.length > 300 || l.name.includes('\0') || typeof l.strength !== 'number' || !Number.isFinite(l.strength) || l.strength < LORA_STRENGTH[0] || l.strength > LORA_STRENGTH[1] || (l.trigger !== undefined && (typeof l.trigger !== 'string' || l.trigger.length > LORA_TRIGGER_CHARS)))
  && new Set(v.map((l: MovieLora) => l.name)).size === v.length;
function itemProblem(i: unknown, ids: ReadonlySet<string>): string | undefined {
  if (!i || typeof i !== 'object') return 'item is not an object';
  const v = i as Partial<MovieItem>;
  if (v.fileStem !== undefined && (v.kind !== 'segment' || !validMovieName(v.fileStem))) return 'invalid scene output name';
  if (!idOk(v.id)) return 'bad item id';
  const at = `item ${v.id}`;
  if (!MOVIE_ITEM_KINDS.includes(v.kind as MovieItemKind)) return `${at}: unknown kind`;
  if (!textOk(v.title) || !textOk(v.text)) return `${at}: bad text`;
  if (!states.includes(v.state as MovieItemState)) return `${at}: unknown state`;
  if (!Array.isArray(v.deps) || v.deps.length > MOVIE_LIMITS.deps || v.deps.some(d => !idOk(d) || !ids.has(d) || d === v.id)) return `${at}: bad dependency`;
  if (new Set(v.deps).size !== v.deps.length) return `${at}: duplicate dependency`;
  if (!Number.isSafeInteger(v.revision) || (v.revision as number) < 1) return `${at}: bad revision`;
  if (!Array.isArray(v.revisions) || v.revisions.length > MOVIE_LIMITS.revisions) return `${at}: bad revisions`;
  if (v.revisions.some(r => !r || !Number.isSafeInteger(r.n) || !textOk(r.text) || (r.result !== undefined && (typeof r.result.outputId !== 'string' || r.result.outputId.length < 1 || r.result.outputId.length > 500 || (r.result.session !== undefined && !idOk(r.result.session)))))) return `${at}: bad revision entry`;
  if (v.locked !== undefined && typeof v.locked !== 'boolean') return `${at}: bad lock`;
  if (v.remake !== undefined && (v.kind !== 'segment' || v.remake !== true)) return `${at}: bad remake mark`;
  if (v.sings !== undefined && (v.kind !== 'segment' || v.sings !== false)) return `${at}: bad singing mark`;
  if (v.forged !== undefined && (v.kind !== 'segment' || v.forged !== true)) return `${at}: bad Prompt Forge mark`;
  if ((v.draft !== undefined || v.forgedFrom !== undefined) && (v.kind !== 'segment' || !v.forged || !textOk(v.draft) || typeof v.forgedFrom !== 'string' || v.forgedFrom.length > 64)) return `${at}: bad Prompt Forge source`;
  if (v.file !== undefined && (v.kind !== 'music' || typeof v.file !== 'string' || v.file.length < 1 || v.file.length > 1024 || v.file.includes('\0'))) return `${at}: bad music file`;
  if (v.mix !== undefined) {
    const x = v.mix, ok = (n: unknown, [lo, hi]: readonly [number, number]) => typeof n === 'number' && Number.isFinite(n) && n >= lo && n <= hi;
    if (v.kind !== 'score' || !x || !['mix', 'h3-reference', 'song'].includes(x.mode) || !ok(x.levelDb, MIX_LIMITS.levelDb) || !ok(x.duckDb, MIX_LIMITS.duckDb) || !ok(x.fadeSeconds, MIX_LIMITS.fadeSeconds)) return `${at}: bad mix settings`;
  }
  if (v.dials !== undefined && (v.kind !== 'segment' || !isDialRows(v.dials))) return `${at}: bad dials`;
  if (v.sampling !== undefined && (v.kind !== 'segment' || samplingProblem(v.sampling))) return `${at}: bad shot sampling`;
  if ([v.lyrics, v.timed, v.fileSeconds, v.bpm, v.language, v.preset, v.vocals, v.trackSeconds, v.enabled].some(x => x !== undefined) && (v.kind !== 'music' || !optText(v.lyrics, MUSIC_TEXT_LIMITS.lyrics) || !optText(v.timed, MUSIC_TEXT_LIMITS.timed) || (v.fileSeconds !== undefined && !num(v.fileSeconds, 0, 86400))
    || (v.bpm !== undefined && (!Number.isInteger(v.bpm) || !num(v.bpm, MUSIC_TEXT_LIMITS.bpm[0], MUSIC_TEXT_LIMITS.bpm[1])))
    || (v.language !== undefined && (typeof v.language !== 'string' || !/^[a-z]{2,8}$/.test(v.language)))
    || (v.preset !== undefined && (typeof v.preset !== 'string' || !/^[a-z0-9-]{1,60}$/.test(v.preset)))
    || (v.vocals !== undefined && typeof v.vocals !== 'boolean')
    || (v.enabled !== undefined && v.enabled !== true)
    || (v.trackSeconds !== undefined && (!Number.isInteger(v.trackSeconds) || !num(v.trackSeconds, MUSIC_TEXT_LIMITS.seconds[0], MUSIC_TEXT_LIMITS.seconds[1]))))) return `${at}: bad music settings`;
  if (v.inputs !== undefined && (v.kind !== 'segment' || sceneInputsProblem(v.inputs))) return `${at}: bad scene inputs${v.kind === 'segment' ? ` (${sceneInputsProblem(v.inputs)})` : ' (scenes only)'}`;
  if (v.loras !== undefined && ((v.kind !== 'segment' && v.kind !== 'music') || !lorasOk(v.loras))) return `${at}: bad LoRAs (shots and the music only)`;
  if (v.kind === 'segment') {
    if (typeof v.seconds !== 'number' || !(v.seconds > 0) || !Number.isFinite(v.seconds)) return `${at}: segment needs seconds`;
    if (v.continuous !== undefined && typeof v.continuous !== 'boolean') return `${at}: bad continuity flag`;
    if (v.blend !== undefined && (!num(v.blend, BLEND_LIMITS[0], BLEND_LIMITS[1]) || v.continuous)) return `${at}: bad blend`;
    if ((v.entry !== undefined && !textOk(v.entry)) || (v.exit !== undefined && !textOk(v.exit))) return `${at}: bad scene state`;
    if (v.model !== undefined && (typeof v.model !== 'string' || v.model.length < 1 || v.model.length > 300 || v.model.includes('\0'))) return `${at}: bad shot model`;
    if (v.family !== undefined && (!isSceneFamily(v.family) || v.model === undefined)) return `${at}: bad shot family`;
    if (v.dialogue !== undefined && (!Array.isArray(v.dialogue) || v.dialogue.length > MOVIE_LIMITS.dialogue
      || v.dialogue.some(d => !d || typeof d.speaker !== 'string' || d.speaker.length < 1 || d.speaker.length > 80 || typeof d.line !== 'string' || d.line.length < (v.scripted ? 0 : 1) /* the dialogue editor adds a line before its words are typed */ || d.line.length > 1000 || (d.delivery !== undefined && (typeof d.delivery !== 'string' || d.delivery.length > 200))))) return `${at}: bad dialogue`;
  } else if (v.seconds !== undefined || v.continuous !== undefined || v.dialogue !== undefined || v.entry !== undefined || v.exit !== undefined || v.model !== undefined || v.family !== undefined || v.blend !== undefined) return `${at}: seconds/continuity are segment-only`;
  return undefined;
}
/** The first problem found, or undefined for a valid manifest (schema, bounds, dangling or cyclic dependencies). */
export function manifestProblem(m: unknown): string | undefined {
  if (!m || typeof m !== 'object') return 'manifest is not an object';
  const v = m as Partial<MovieManifest>;
  if (v.filePattern !== undefined && !validMovieName(v.filePattern)) return 'invalid movie output pattern';
  if (v.version !== MOVIE_MANIFEST_VERSION) return 'unsupported manifest version';
  if (!idOk(v.id) || !textOk(v.title) || !textOk(v.aspect)) return 'bad manifest header';
  if (typeof v.targetSeconds !== 'number' || !(v.targetSeconds > 0) || !Number.isFinite(v.targetSeconds)) return 'bad target length';
  if (v.media !== undefined && (!Array.isArray(v.media) || v.media.length > MOVIE_LIMITS.media || new Set(v.media.map(x => x?.path)).size !== v.media.length
    || v.media.some(x => !mediaOk({ path: x?.path, media: x?.media }) || Object.keys(x).some(k => !['path', 'media', 'sourceDuration', 'characterId', 'note', 'role', 'label', 'placedBy', 'everywhere', 'instructions', 'who', 'whoAxis', 'boxes'].includes(k)) || !!peopleProblem(x) || (x.characterId !== undefined && !idOk(x.characterId)) || (x.sourceDuration !== undefined && !num(x.sourceDuration, 0, 36000)) || !optText(x.instructions, 4000) || (x.placedBy !== undefined && x.placedBy !== 'plan') || (x.everywhere !== undefined && x.everywhere !== true) || !optText(x.note, MOVIE_LIMITS.note)
      || (x.role !== undefined && !MEDIA_ROLES.includes(x.role)) || !optText(x.label, 40)))) return 'bad media pool';
  if (v.refmods !== undefined && !refmodsOk(v.refmods)) return 'bad RefMods';
  if (v.render !== undefined && renderProblem(v.render)) return 'bad render settings';
  if (v.wanted !== undefined && wantedProblem(v.wanted)) return 'bad wanted length';
  if (!Array.isArray(v.items) || v.items.length > MOVIE_LIMITS.items) return 'bad item list';
  const ids = new Set<string>();
  for (const i of v.items) { const id = (i as MovieItem | undefined)?.id; if (typeof id === 'string') { if (ids.has(id)) return `duplicate item id ${id}`; ids.add(id); } }
  for (const i of v.items) { const p = itemProblem(i, ids); if (p) return p; }
  // Cycle check (depth-first with colours).
  const by = new Map(v.items.map(i => [i.id, i])), colour = new Map<string, 1 | 2>();
  const visit = (id: string): boolean => {
    if (colour.get(id) === 2) return false;
    if (colour.get(id) === 1) return true;
    colour.set(id, 1);
    for (const d of by.get(id)!.deps) if (visit(d)) return true;
    colour.set(id, 2); return false;
  };
  for (const i of v.items) if (visit(i.id)) return 'dependency cycle';
  return undefined;
}
export const isMovieManifest = (m: unknown): m is MovieManifest => manifestProblem(m) === undefined;
const samplingOk = (s: { steps?: unknown; cfg?: unknown }) => (s.steps === undefined || (Number.isInteger(s.steps) && num(s.steps, SAMPLING_LIMITS.steps[0], SAMPLING_LIMITS.steps[1])))
  && (s.cfg === undefined || num(s.cfg, SAMPLING_LIMITS.cfg[0], SAMPLING_LIMITS.cfg[1]));
/** Steps (whole, 1–150) and CFG (0–30), both optional, nothing else. Mirrored by `movie_store.rs`. */
export function samplingProblem(x: unknown): string | undefined {
  if (!x || typeof x !== 'object' || Array.isArray(x)) return 'not an object';
  if (Object.keys(x).some(k => !['steps', 'cfg'].includes(k))) return 'unknown field';
  return samplingOk(x as ShotSampling) ? undefined : 'out of range';
}
/** The movie's render settings: a known source, a resolution choice name, a model file name, optional Steps/CFG. */
export function renderProblem(x: unknown): string | undefined {
  if (!x || typeof x !== 'object' || Array.isArray(x)) return 'not an object';
  const v = x as MovieRender;
  if (Object.keys(v).some(k => !['source', 'model', 'family', 'resolution', 'steps', 'cfg', 'dials', 'loras', 'speed'].includes(k))) return 'unknown field';
  if (v.source !== 'movie' && v.source !== 'generate') return 'bad source';
  if (v.model !== undefined && (typeof v.model !== 'string' || v.model.length < 1 || v.model.length > 300 || v.model.includes('\0'))) return 'bad model';
  if (v.family !== undefined && (!isSceneFamily(v.family) || v.model === undefined)) return 'bad model family';
  if (v.resolution !== undefined && (typeof v.resolution !== 'string' || v.resolution.length < 1 || v.resolution.length > 20)) return 'bad resolution';
  if (v.dials !== undefined && !isDialRows(v.dials)) return 'bad dials';
  if (v.loras !== undefined && !lorasOk(v.loras)) return 'bad LoRAs';
  if (v.speed !== undefined && v.speed !== 'normal' && !isSpeed(v.speed)) return 'bad speed';
  return samplingOk(v) ? undefined : 'bad sampling';
}
/** Parses stored text; throws a readable error instead of half-loading a damaged or newer manifest. */
export function parseManifest(text: string): MovieManifest {
  let v: unknown;
  try { v = JSON.parse(text); } catch { throw new Error('The movie file is not valid JSON.'); }
  const p = manifestProblem(v);
  if (p) throw new Error(`The movie file is not usable: ${p}.`);
  return v as MovieManifest;
}
export const serializeManifest = (m: MovieManifest): string => {
  const p = manifestProblem(m);
  if (p) throw new Error(`Refusing to save an invalid movie: ${p}.`);
  return JSON.stringify(m);
};

export const newMovie = (id: string, title: string, targetSeconds = 30, aspect = '16:9'): MovieManifest =>
  ({ version: MOVIE_MANIFEST_VERSION, id, title, targetSeconds, aspect, items: [newItem('brief', 'brief', title)] });
/** Brief edits: the story is the brief item's text (a new revision, downstream goes stale); title, length and aspect are header fields. */
export function setBrief(m: MovieManifest, b: { title?: string; story?: string; targetSeconds?: number; aspect?: string }): MovieManifest {
  let next: MovieManifest = { ...m, title: b.title ?? m.title, targetSeconds: b.targetSeconds ?? m.targetSeconds, aspect: b.aspect ?? m.aspect };
  next = { ...next, items: next.items.map(i => i.id === 'brief' ? { ...i, title: next.title } : i) };
  return b.story === undefined ? next : editItem(next, 'brief', b.story);
}
/** File names are relative stems only. The output directory stays under Studio's control. */
export function validMovieName(value: unknown): value is string {
  if (typeof value !== 'string' || !value || value.length > 80) return false;
  const stem = value.replaceAll('%scene%', '01').replaceAll('%take%', '01').replaceAll('%seed%', '9'.repeat(16));
  if (stem.length > 110) return false;
  return /^[a-z0-9_-]+$/i.test(stem) && !/^(con|prn|aux|nul|com[0-9]|lpt[0-9])$/i.test(stem);
}

export function movieFileStem(m: MovieManifest, shot: MovieItem): string | undefined {
  const pattern = shot.fileStem || m.filePattern;
  if (!pattern) return undefined;
  const index = m.items.filter(s => s.kind === 'segment').findIndex(s => s.id === shot.id);
  const number = String(index + 1).padStart(2, '0');
  // Keep author labels such as 31A and 42C when a sequence has split shots.
  const label = shot.title.match(/^([0-9]{1,4}[a-z]?)(?=\s|[-_.]|$)/i)?.[1]?.padStart(2, '0');
  return pattern.replaceAll('%scene%', label || number).replaceAll('%take%', number);
}

export function setItemTitle(m: MovieManifest, id: string, title: string): MovieManifest { return replaceItem(m, id, i => ({ ...i, title })); }
const pathOk = (p: unknown): p is string => typeof p === 'string' && p.length >= 1 && p.length <= 1024 && !p.includes('\0');
const KINDS: readonly SceneMediaKind[] = ['image', 'video', 'audio'];
const mediaOk = (x: unknown): boolean => !!x && typeof x === 'object' && pathOk((x as SceneMedia).path) && KINDS.includes((x as SceneMedia).media);
const num = (x: unknown, lo: number, hi: number) => typeof x === 'number' && Number.isFinite(x) && x >= lo && x <= hi;
const optText = (x: unknown, max: number) => x === undefined || (typeof x === 'string' && x.length <= max);
const REF_KEYS = new Set(['path', 'media', 'mediaMode', 'second', 'strength', 'trimStart', 'trimEnd', 'sourceDuration', 'videoRole', 'label', 'instructions', 'who', 'whoAxis', 'boxes', 'keep', 'drop', 'description']);
/** Up to eight different RefMods, strength above 0 and at most 1 (`jobs_video.rs::validate_refmods`). Mirrored by `movie_store.rs`. */
const refmodsOk = (x: unknown): x is SceneRefMod[] => Array.isArray(x) && x.length <= MOVIE_LIMITS.refmods && new Set(x.map(r => r?.name)).size === x.length
  && x.every(r => !!r && typeof r === 'object' && Object.keys(r).every(k => ['name', 'strength', 'description', 'kinds'].includes(k)) && typeof r.name === 'string' && r.name.length >= 1 && r.name.length <= 300 && !r.name.includes('\0')
    && num(r.strength, Number.MIN_VALUE, 1) && typeof r.description === 'string' && r.description.length <= MOVIE_LIMITS.refmodText && (r.kinds === undefined || (Array.isArray(r.kinds) && r.kinds.length <= 3 && r.kinds.every((k: unknown) => KINDS.includes(k as SceneMediaKind)))));
/** The first problem of a scene's inputs (bounded, typed, no unknown keys), or undefined. Mirrored by `movie_store.rs`. */
export function sceneInputsProblem(x: unknown): string | undefined {
  if (!x || typeof x !== 'object' || Array.isArray(x)) return 'not an object';
  const v = x as SceneInputs;
  if (Object.keys(v).some(k => !['first', 'last', 'source', 'sourceStrength', 'refs', 'refmods'].includes(k))) return 'unknown field';
  for (const k of ['first', 'last', 'source'] as const) if (v[k] !== undefined && (!mediaOk(v[k]) || Object.keys(v[k]!).length !== 2)) return `bad ${k}`;
  if (v.sourceStrength !== undefined && (!v.source || !num(v.sourceStrength, 0, 1))) return 'bad source strength';
  if (v.refmods !== undefined && (!refmodsOk(v.refmods) || (v.refmods.length > 0 && !!(v.first || v.last || v.source)))) return 'bad RefMods';
  if (v.refs === undefined) return undefined;
  if (!Array.isArray(v.refs) || v.refs.length > MOVIE_LIMITS.sceneRefs) return 'bad references';
  for (const r of v.refs) {
    if (!mediaOk(r) || Object.keys(r).some(k => !REF_KEYS.has(k))) return 'bad reference';
    if (!['video', 'audio', 'video_audio'].includes(r.mediaMode) || !num(r.second, 0, 3600) || !num(r.strength, 0, 10)) return 'bad reference settings';
    if (![r.trimStart, r.trimEnd, r.sourceDuration].every(t => t === undefined || num(t, 0, 36000))) return 'bad trim';
    if (r.videoRole !== undefined && r.videoRole !== 'motion' && r.videoRole !== 'one_motion') return 'bad reference role';
    if (!optText(r.label, 40) || ![r.instructions, r.keep, r.drop, r.description].every(t => optText(t, 4000))) return 'bad reference text';
    const people = peopleProblem(r);
    if (people) return people;
  }
  return undefined;
}
/** Adds files to the movie's media pool (no repeats, at most 32); nothing is stale — the pool only feeds the planner. */
export function addMedia(m: MovieManifest, items: readonly MovieMedia[]): MovieManifest {
  const pool = [...(m.media ?? [])];
  for (const x of items) if (!pool.some(p => p.path === x.path) && pool.length < MOVIE_LIMITS.media && mediaOk(x)) pool.push({ path: x.path, media: x.media, ...(x.note ? { note: x.note.slice(0, MOVIE_LIMITS.note) } : {}) });
  return { ...m, media: pool };
}
export const removeMedia = (m: MovieManifest, path: string): MovieManifest => { const pool = (m.media ?? []).filter(x => x.path !== path); return { ...m, media: pool.length ? pool : undefined }; };
/** Removes a medium from the movie and from every scene that used it. */
export const dropMedia = (m: MovieManifest, path: string): MovieManifest => (m.media ?? []).some(x => x.path === path) ? removeMedia(assignMedia(m, path, []).movie, path) : m;
export const setMediaNote = (m: MovieManifest, path: string, note: string): MovieManifest =>
  ({ ...m, media: (m.media ?? []).map(x => x.path === path ? { ...x, note: note.trim() ? note.slice(0, MOVIE_LIMITS.note) : undefined } : x).map(x => x.note === undefined ? (({ note: _n, ...rest }) => rest)(x) : x) });
/** How a medium is used where it is used (read from the first scene holding it), else its pool preference, else reference. */
export function roleOf(m: MovieManifest, path: string): MediaRole {
  for (const i of m.items) {
    if (i.kind !== 'segment' || !i.inputs) continue;
    const v = i.inputs;
    if (v.first?.path === path) return 'first';
    if (v.last?.path === path) return 'last';
    if (v.source?.path === path) return 'source';
    if (v.refs?.some(r => r.path === path)) return 'reference';
  }
  return (m.media ?? []).find(x => x.path === path)?.role ?? 'reference';
}
/** Where the user placed a medium themselves (binding for the planner): its scenes, unless the plan placed it there. */
export const placedByUser = (m: MovieManifest, path: string): string[] => (m.media ?? []).find(x => x.path === path)?.placedBy === 'plan' ? [] : scenesUsing(m, path);
/** The scenes a medium is used in (read from their inputs, so it never drifts from what a scene really holds). */
export const scenesUsing = (m: MovieManifest, path: string): string[] => m.items.filter(i => i.kind === 'segment' && sceneFiles(i).includes(path)).map(i => i.id);
/**
 * Puts a pool medium into exactly the given scenes with its role (and Director label for references) and takes it out of all others.
 * MiniMax H3 does not mix frames with references in one take, so a scene that would mix them is refused and named in `refused`;
 * a frame or source role needs a picture or clip. Changed scenes get a new revision (made ones go outdated).
 */
export function assignMedia(m: MovieManifest, path: string, scenes: readonly string[], role: MediaRole = 'reference', label?: string, director?: Omit<MediaDirector, 'label'>): { movie: MovieManifest; refused: string[] } {
  const item = (m.media ?? []).find(x => x.path === path);
  if (!item) throw new Error('This medium is not in the movie.');
  if ((role === 'first' || role === 'last') && item.media !== 'image') throw new Error('Only a picture can be a first or last frame.');
  if (role === 'source' && item.media !== 'video') throw new Error('Only a clip can be a source.');
  const want = new Set(scenes), refused: string[] = [];
  // The Director options stay with a reference: given ones replace them; a new label starts its people afresh (as in Prompt Forge).
  const kept: Omit<MediaDirector, 'label'> = director ?? (label === item.label ? (({ label: _l, ...rest }) => rest)(mediaDirector(item)) : item.instructions ? { instructions: item.instructions } : {});
  const media: MovieMedia = { path: item.path, media: item.media, ...(item.note ? { note: item.note } : {}), ...(role !== 'reference' ? { role } : {}), ...(role === 'reference' ? mediaDirector({ path, media: item.media, ...kept, label }) : {}), ...(item.everywhere && role === 'reference' ? { everywhere: true as const } : {}) };
  let next: MovieManifest = { ...m, media: (m.media ?? []).map(x => x.path === path ? media : x) };
  for (const scene of next.items.filter(i => i.kind === 'segment')) {
    const v = scene.inputs ?? {};
    const without: SceneInputs = {
      ...(v.first && v.first.path !== path ? { first: v.first } : {}), ...(v.last && v.last.path !== path ? { last: v.last } : {}),
      ...(v.source && v.source.path !== path ? { source: v.source, ...(v.sourceStrength !== undefined ? { sourceStrength: v.sourceStrength } : {}) } : {}), ...((v.refs ?? []).some(r => r.path !== path) ? { refs: (v.refs ?? []).filter(r => r.path !== path) } : {}), ...(v.refmods?.length ? { refmods: v.refmods } : {}),
    };
    let inputs = without;
    if (want.has(scene.id)) {
      const frames = !!(without.first || without.last), refs = !!without.refs?.length || !!without.refmods?.length;
      // An LTX scene's keyframes are set in its own Inputs (they need a time); one already there stays exactly as it is.
      const ltx = !!sceneFamily(next, scene);
      if (ltx && role === 'reference') { inputs = v; if (!(v.refs ?? []).some(r => r.path === path)) refused.push(scene.id); }
      // MiniMax H3 has no source role; its clips are references.
      else if (role === 'reference' ? frames : !ltx && (refs || role === 'source')) { refused.push(scene.id); }
      else if (role === 'reference') {
        // Already a reference there: updated in its place, keeping what the scene set itself (strength, trims, keep/drop).
        const had = (v.refs ?? []).find(r => r.path === path);
        const own = had ? Object.fromEntries(Object.entries(had).filter(([k]) => !(DIRECTOR_KEYS as readonly string[]).includes(k) && k !== 'description')) as unknown as SceneRef : undefined;
        inputs = had ? { ...without, refs: (v.refs ?? []).map(r => r.path === path ? { ...mediaRef(media), ...own! } : r) } : { ...without, refs: [...(without.refs ?? []), mediaRef(media)].slice(0, MOVIE_LIMITS.sceneRefs) };
      }
      else inputs = { ...without, [role]: { path, media: item.media } };
    }
    if (JSON.stringify(inputs) !== JSON.stringify(scene.inputs ?? {})) next = setSceneInputs(next, scene.id, inputs);
  }
  return { movie: next, refused };
}
/**
 * Puts every medium marked *in every scene* into every scene as a reference (locked scenes excepted). MiniMax H3 does not mix frames with
 * references in one take, so a scene's first/last frame pictures become references of that scene; a scene with no room left under
 * H3's reference counts (12 items, 9 pictures, 3 clips, 3 sounds) is skipped and named in `skipped`. Changed scenes get a new revision.
 */
export function ensureEverywhere(m: MovieManifest, only?: (scene: MovieItem) => boolean): { movie: MovieManifest; skipped: { scene: string; path: string }[] } {
  const keep = (m.media ?? []).filter(x => x.everywhere);
  const skipped: { scene: string; path: string }[] = [];
  if (!keep.length) return { movie: m, skipped };
  let next = m;
  // A made scene's clip already exists with the references it had; it goes back to *not made* only when the user asks for it.
  for (const scene of m.items.filter(i => i.kind === 'segment' && !i.locked && i.state !== 'done' && (!only || only(i)))) {
    const v = scene.inputs ?? {};
    const missing = keep.filter(x => !sceneFiles(scene).includes(x.path) || v.first?.path === x.path || v.last?.path === x.path);
    if (!missing.length) continue;
    // An LTX reference is a keyframe — the picture itself appears in the clip — so a medium meant for every scene stays out of it.
    if (sceneFamily(m, scene)) { missing.forEach(x => skipped.push({ scene: scene.id, path: x.path })); continue; }
    const asRef = (p: SceneMedia): SceneRef => { const x = (m.media ?? []).find(y => y.path === p.path); return x ? mediaRef(x) : { path: p.path, media: p.media, mediaMode: 'video', second: 0, strength: 1 }; };
    const refs: SceneRef[] = [...(v.refs ?? [])];
    for (const f of [v.first, v.last]) if (f && !refs.some(r => r.path === f.path)) refs.push(asRef(f));
    for (const x of missing) {
      if (refs.some(r => r.path === x.path)) continue;
      const kinds = [...refs.map(r => r.media), x.media];
      const n = (k: string) => kinds.filter(y => y === k).length;
      if (kinds.length > 12 || n('image') > 9 || n('video') > 3 || n('audio') > 3 || refs.length >= MOVIE_LIMITS.sceneRefs) { skipped.push({ scene: scene.id, path: x.path }); continue; }
      refs.unshift(asRef(x));
    }
    next = setSceneInputs(next, scene.id, { ...(v.source ? { source: v.source } : {}), refs, ...(v.refmods?.length ? { refmods: v.refmods } : {}) });
  }
  return { movie: next, skipped };
}
/** Marks a medium *in every scene* (a reference; a picture without a Director label gets the first free character label) or takes the mark off (it stays where it is). */
export function setEverywhere(m: MovieManifest, path: string, on: boolean): { movie: MovieManifest; skipped: { scene: string; path: string }[] } {
  const item = (m.media ?? []).find(x => x.path === path);
  if (!item) throw new Error('This medium is not in the movie.');
  if (!on) return { movie: { ...m, media: (m.media ?? []).map(x => x.path === path ? (({ everywhere: _e, ...rest }) => rest)(x) : x) }, skipped: [] };
  const used = new Set((m.media ?? []).map(x => x.label).filter(Boolean));
  const label = item.label ?? (item.media === 'image' ? [1, 2, 3, 4, 5, 6, 7, 8].map(n => `character-${n}`).find(l => !used.has(l)) : undefined);
  // A reference the user keeps everywhere (their placement, binding) with its Director options; a new label starts its people afresh.
  const media = (m.media ?? []).map(x => x.path === path ? { path: x.path, media: x.media, ...(x.note ? { note: x.note } : {}), ...mediaDirector(label === x.label ? x : { path, media: x.media, instructions: x.instructions, label }), everywhere: true as const } : x);
  return ensureEverywhere({ ...m, media });
}
/** One setting applied to several media at once (the media pool's multi-selection). */
export type MediaBulk =
  | { kind: 'role'; role: MediaRole } | { kind: 'label'; label?: string } | { kind: 'instructions'; text: string }
  | { kind: 'scene'; scene: string } | { kind: 'auto' } | { kind: 'everywhere'; on: boolean } | { kind: 'remove' };
/**
 * Applies one setting to every selected medium that can take it, through the same rules as one medium's panel: a role only where the
 * medium can be that (a frame needs a picture, a source a clip), a label only on pictures used as references, what to take from it
 * only on references. `skipped` = media that could not take it, `refused` = scenes that refused a reference (frames there), `full` =
 * scenes without room for *Keep in every scene*.
 */
export function bulkMedia(m: MovieManifest, paths: readonly string[], action: MediaBulk): { movie: MovieManifest; skipped: string[]; refused: string[]; full: string[] } {
  let next = m;
  const skipped: string[] = [], refused = new Set<string>(), full = new Set<string>();
  for (const path of paths) {
    const x = (next.media ?? []).find(y => y.path === path);
    if (!x) continue;
    const role = roleOf(next, path), used = scenesUsing(next, path);
    const keep = (({ label: _l, ...rest }) => rest)(mediaDirector(x));
    const run = (scenes: readonly string[], r: MediaRole, label?: string, director?: Omit<MediaDirector, 'label'>) => { const out = assignMedia(next, path, scenes, r, label, director); next = out.movie; out.refused.forEach(id => refused.add(id)); };
    switch (action.kind) {
      case 'role':
        if ((action.role === 'first' || action.role === 'last') && x.media !== 'image' || action.role === 'source' && x.media !== 'video' || role === action.role) { if (role !== action.role) skipped.push(path); break; }
        run(used, action.role, action.role === 'reference' ? x.label : undefined, action.role === 'reference' ? keep : undefined); break;
      case 'label':
        if (x.media !== 'image' || role !== 'reference') { skipped.push(path); break; }
        run(used, 'reference', action.label, x.instructions ? { instructions: x.instructions } : {}); break;
      case 'instructions':
        if (role !== 'reference') { skipped.push(path); break; }
        run(used, 'reference', x.label, { ...keep, instructions: action.text.trim() ? action.text.slice(0, 4000) : undefined }); break;
      case 'scene': run([...new Set([...used, action.scene])], role, x.label, keep); break;
      case 'auto': run([], role, x.label, keep); break;
      case 'everywhere': { if (role !== 'reference' || !!x.everywhere === action.on) { if (role !== 'reference') skipped.push(path); break; } const out = setEverywhere(next, path, action.on); next = out.movie; out.skipped.forEach(s => full.add(s.scene)); break; }
      case 'remove': next = dropMedia(next, path); break;
    }
  }
  return { movie: next, skipped, refused: [...refused], full: [...full] };
}
/**
 * The *Keep / Remake* switch of a made scene: Remake marks it for *Make the movie* to make again (nothing changes yet — the clip and
 * the film stay until the new clip is there); Keep takes the mark off. Only a made, unlocked scene can be marked.
 */
export function setRemake(m: MovieManifest, id: string, on: boolean): MovieManifest {
  const scene = m.items.find(i => i.id === id && i.kind === 'segment');
  if (!scene || !!scene.remake === on || (on && (scene.state !== 'done' || scene.locked))) return m;
  return { ...m, items: m.items.map(i => i.id !== id ? i : on ? { ...i, remake: true as const } : (({ remake: _r, ...rest }) => rest)(i)) };
}
/** Every file a scene uses (frames, source, references), in order, without repeats. */
export const sceneFiles = (i: MovieItem): string[] => [...new Set([i.inputs?.first?.path, i.inputs?.last?.path, i.inputs?.source?.path, ...(i.inputs?.refs ?? []).map(r => r.path)].filter((p): p is string => !!p))];
/** The movie's length is the sum of its scenes' lengths (the header keeps it for the planner and the music bed). */
export const scenesSeconds = (m: MovieManifest): number => Math.round(m.items.filter(i => i.kind === 'segment').reduce((a, i) => a + (i.seconds ?? 0), 0) * 1000) / 1000;
const withTotal = (m: MovieManifest): MovieManifest => { const t = scenesSeconds(m); return t > 0 && t !== m.targetSeconds ? { ...m, targetSeconds: t } : m; };
const sceneDeps = (m: MovieManifest) => [m.items.find(i => i.kind === 'story')?.id ?? 'brief'];
/** The music goes to H3 as each scene's own slice of the track (only while the film gets music at all). */
export const musicPerScene = (m: MovieManifest): boolean => musicOn(m) && ['h3-reference', 'song'].includes(hasKind(m, 'score')?.mix?.mode ?? '') && !!hasKind(m, 'music')?.file;
/** The movie is a music video: its scenes are made to the song and the film's sound is the song itself. */
export const songMode = (m: MovieManifest): boolean => musicPerScene(m) && hasKind(m, 'score')?.mix?.mode === 'song';
/**
 * After an edit of the scene list: with music per scene, every made scene that starts at another time than before is outdated (its slice of
 * the track moved). LTX scenes and members of a seamless chain are left alone: they get no slice and cannot be made in this mode.
 */
export function staleMovedScenes(before: MovieManifest, next: MovieManifest): MovieManifest {
  if (!musicPerScene(next)) return next;
  const starts = (m: MovieManifest) => { const out = new Map<string, number>(); let t = 0; for (const s of m.items) if (s.kind === 'segment') { out.set(s.id, t); t += s.seconds ?? 0; } return out; };
  const from = starts(before), to = starts(next);
  const moved = (i: MovieItem) => i.kind === 'segment' && i.state === 'done' && from.has(i.id) && Math.abs(from.get(i.id)! - to.get(i.id)!) > 1e-6;
  return { ...next, items: next.items.map(i => moved(i) && takesMusic(next, i) ? { ...i, state: 'stale' as const } : i) };
}
/** The track each scene is made with, or null when the scenes get none. */
const sceneMusic = (m: MovieManifest): string | null => musicPerScene(m) ? `${songMode(m) ? 'song:' : ''}${hasKind(m, 'music')!.file!}` : null;
/** Whether per-scene music reaches this scene: LTX scenes and members of a seamless chain get no slice. */
const takesMusic = (m: MovieManifest, i: MovieItem) => i.kind === 'segment' && !sceneFamily(m, i) && sceneGroup(m, i.id).length === 1;
/** After a change of the music settings: scenes made with another track, or with none, are outdated. */
export function staleMusicScenes(before: MovieManifest, next: MovieManifest): MovieManifest {
  if (sceneMusic(before) === sceneMusic(next)) return next;
  return { ...next, items: next.items.map(i => i.state === 'done' && takesMusic(next, i) ? { ...i, state: 'stale' as const } : i) };
}
/** What a scene was made from when only a music change outdated it. */
export interface MusicMade { item: MovieItem; music: string | null; at: number; from: string }
const sceneStart = (m: MovieManifest, id: string) => { let t = 0; for (const s of m.items) if (s.kind === 'segment') { if (s.id === id) break; t += s.seconds ?? 0; } return t; };
const madeFrom = (m: MovieManifest, i: MovieItem) => JSON.stringify([m.render ?? null, i.deps.map(d => m.items.find(x => x.id === d)?.revision ?? 0)]);
/**
 * Follows a music change: remembers in `made` the scenes it outdated, and marks one done again when the music is back to what it was made
 * with and nothing else about it changed since (its own content, what it is built on, the render settings, its place in the song).
 */
export function followMusic(before: MovieManifest, next: MovieManifest, made: Map<string, MusicMade>): MovieManifest {
  const music = sceneMusic(next);
  if (sceneMusic(before) === music) return next;
  const was = new Map(before.items.map(i => [i.id, i]));
  const items = next.items.map(i => {
    if (i.kind !== 'segment' || i.state !== 'stale') return i;
    const old = was.get(i.id);
    if (old?.state === 'done') { made.set(i.id, { item: old, music: sceneMusic(before), at: sceneStart(before, i.id), from: madeFrom(before, old) }); return i; }
    const m = made.get(i.id);
    if (!m || m.music !== music || music !== null && Math.abs(m.at - sceneStart(next, i.id)) > 1e-6 || m.from !== madeFrom(next, i) || JSON.stringify({ ...i, state: 'done' }) !== JSON.stringify({ ...m.item, state: 'done' })) return i;
    made.delete(i.id);
    return m.item;
  });
  return { ...next, items };
}
/** Adds an empty scene after `afterId` (or at the end) with the given length; the final film then depends on it and goes stale. */
export function addScene(m: MovieManifest, seconds: number, afterId?: string): MovieManifest {
  if (m.items.filter(i => i.kind === 'segment').length >= 60) throw new Error('A movie holds at most 60 scenes.');
  const { movie: added, id } = addSceneOnly(m, seconds, afterId);
  // Only the new scene takes the media kept in every scene; the others stay exactly as they are.
  return staleMovedScenes(m, ensureEverywhere(added, i => i.id === id).movie);
}
function addSceneOnly(m: MovieManifest, seconds: number, afterId?: string): { movie: MovieManifest; id: string } {
  const used = new Set(m.items.map(i => i.id)); let k = 1; while (used.has(`seg-${k}`)) k++;
  const scene = newItem(`seg-${k}`, 'segment', '', sceneDeps(m), '', { seconds, continuous: false });
  const at = afterId ? m.items.findIndex(i => i.id === afterId) : -1;
  const items = at >= 0 ? [...m.items.slice(0, at + 1), scene, ...m.items.slice(at + 1)] : (() => { const f = m.items.findIndex(i => i.id === 'final'); return f >= 0 ? [...m.items.slice(0, f), scene, ...m.items.slice(f)] : [...m.items, scene]; })();
  let next: MovieManifest = { ...m, items };
  const all = next.items.filter(i => i.kind === 'segment').map(i => i.id);
  next = next.items.some(i => i.id === 'final') ? reviseItem(next, 'final', { deps: all }, true) : { ...next, items: [...next.items, newItem('final', 'assemble', 'Film', all)] };
  return { movie: withTotal(next), id: scene.id };
}
/** Removes a scene (never a locked one); what was built from it goes stale and a following continued scene becomes a cut. */
export const removeScene = (m: MovieManifest, id: string): MovieManifest => staleMovedScenes(m, removeSceneOnly(m, id));
function removeSceneOnly(m: MovieManifest, id: string): MovieManifest {
  const cur = m.items.find(i => i.id === id && i.kind === 'segment');
  if (!cur) throw new Error(`Unknown scene ${id}.`);
  if (cur.locked) throw new Error(`${cur.title || id} is locked; unlock it first.`);
  const scenes = m.items.filter(i => i.kind === 'segment'), at = scenes.findIndex(i => i.id === id), after = scenes[at + 1];
  const stale = new Set(downstream(m, id));
  let next: MovieManifest = { ...m, items: m.items.filter(i => i.id !== id).map(i => ({ ...i, deps: i.deps.filter(d => d !== id), ...(stale.has(i.id) && i.state === 'done' ? { state: 'stale' as const } : {}) })) };
  // Without its chain's first scene, the next one has nothing left to continue; it never joins the chain before it.
  if (after?.continuous && !cur.continuous) next = reviseItem(next, after.id, { continuous: false }, true);
  if (!next.items.some(i => i.kind === 'segment')) next = { ...next, items: next.items.filter(i => i.id !== 'final') };
  return withTotal(cutForeignSeams(next));
}
/** Moves a pool medium to position `to` (clamped). Only the order changes: the planner's ids (m1, m2, …) follow it, nothing goes stale. */
export function moveMedia(m: MovieManifest, path: string, to: number): MovieManifest {
  const pool = [...(m.media ?? [])], from = pool.findIndex(x => x.path === path);
  if (from < 0) return m;
  const at = Math.max(0, Math.min(pool.length - 1, Math.round(to)));
  if (at === from) return m;
  const [x] = pool.splice(from, 1); pool.splice(at, 0, x);
  return { ...m, media: pool };
}
/** The scene ids of the group a scene moves with: the scene that starts its seamless chain and every scene continuing it. */
export function sceneGroup(m: MovieManifest, id: string): string[] {
  const scenes = m.items.filter(i => i.kind === 'segment'), at = scenes.findIndex(i => i.id === id);
  if (at < 0) return [];
  let start = at; while (start > 0 && scenes[start].continuous) start--;
  let end = at; while (end + 1 < scenes.length && scenes[end + 1].continuous) end++;
  return scenes.slice(start, end + 1).map(i => i.id);
}
/**
 * Moves a scene — together with the seamless chain it belongs to, because a continued scene is made from the clip before it — so that the
 * group starts before scene `beforeId`'s group (or at the end when `beforeId` is null). Made clips stay valid: cuts are made on their own
 * and a chain moves whole. The joined film and the scored film go outdated; in H3 music-reference mode every made cut whose place in
 * the film changes goes outdated too (its slice of the track moved). Locked scenes may move (their content does not change).
 */
export function moveScene(m: MovieManifest, id: string, beforeId: string | null): MovieManifest {
  const scenes = m.items.filter(i => i.kind === 'segment');
  const group = sceneGroup(m, id);
  if (!group.length) throw new Error(`Unknown scene ${id}.`);
  if (beforeId !== null && group.includes(beforeId)) return m;
  const rest = scenes.filter(i => !group.includes(i.id));
  // A drop inside another chain lands before that whole chain.
  let at = rest.length;
  if (beforeId !== null) {
    const target = sceneGroup(m, beforeId)[0];
    at = rest.findIndex(i => i.id === target);
    if (at < 0) throw new Error(`Unknown scene ${beforeId}.`);
  }
  const moved = group.map(g => scenes.find(i => i.id === g)!);
  const order = [...rest.slice(0, at), ...moved, ...rest.slice(at)];
  if (order.every((s, n) => s.id === scenes[n].id)) return m;
  // The first scene of a group never continues what now stands before it.
  return scenesInOrder(m, order, new Set([group[0]]));
}
/** The movie with its scenes in `order`; those in `cut` no longer continue the scene before them, and what the new order outdates is marked. */
function scenesInOrder(m: MovieManifest, order: readonly MovieItem[], cut: ReadonlySet<string>, was = m): MovieManifest {
  // Scenes in their new order, put back where the scenes were in the item list (other items keep their places).
  let k = 0;
  const items = m.items.map(i => i.kind === 'segment' ? order[k++] : i);
  let next: MovieManifest = { ...m, items };
  for (const s of order) if (s.continuous && cut.has(s.id)) next = reviseItem(next, s.id, { continuous: false }, true);
  next = staleMovedScenes(was, next);
  const all = order.map(i => i.id);
  if (next.items.some(i => i.id === 'final')) next = reviseItem(next, 'final', { deps: all }, true);
  // The film is joined in scene order: a made film (and what was built from it) is outdated even when its dependency list already matched.
  const stale = new Set(['final', ...downstream(next, 'final')]);
  return { ...next, items: next.items.map(i => stale.has(i.id) && i.state === 'done' ? { ...i, state: 'stale' as const } : i) };
}
/** Where the scenes of a changed plan outline land: for each one the movie scene's id, or null for a new scene; `dropped` are movie scenes whose outline scene was removed. */
export interface SceneOrder { lands: (string | null)[]; dropped: string[] }
/**
 * The movie with its scenes as a changed outline has them: scenes move with everything they hold (made clips too), new empty ones are
 * put in, dropped ones leave (never a locked one), and scenes the outline does not reach stay behind them. A scene that continued the
 * clip of another scene than the one now before it becomes a cut.
 */
export function arrangeScenes(m: MovieManifest, o: SceneOrder): MovieManifest {
  const scenes = m.items.filter(i => i.kind === 'segment'), own = new Map(scenes.map(i => [i.id, i])), taken = new Set<string>();
  let next = m;
  const lands = o.lands.map(id => {
    if (id !== null && own.has(id) && !taken.has(id)) { taken.add(id); return id; }
    const added = addSceneOnly(next, 5);
    next = added.movie;
    return added.id;
  });
  // New scenes come first, so none of them takes the id of a dropped one.
  for (const id of new Set(o.dropped)) if (own.has(id) && !taken.has(id) && !own.get(id)!.locked) next = removeSceneOnly(next, id);
  const now = next.items.filter(i => i.kind === 'segment'), landed = new Set(lands);
  const order = [...lands.map(id => now.find(i => i.id === id)!), ...now.filter(i => !landed.has(i.id))];
  const before = new Map(scenes.map((s, n) => [s.id, scenes[n - 1]?.id]));
  const cut = new Set(order.filter((s, n) => before.get(s.id) !== order[n - 1]?.id).map(s => s.id));
  if (order.every((s, n) => s.id === now[n].id) && !order.some(s => s.continuous && cut.has(s.id))) return staleMovedScenes(m, next);
  return cutForeignSeams(scenesInOrder(next, order, cut, m));
}
/** Replaces a scene's inputs (empty parts dropped); a change is a new revision and stales what was built from the scene. */
export function setSceneInputs(m: MovieManifest, id: string, inputs: SceneInputs): MovieManifest {
  if (!m.items.some(i => i.id === id && i.kind === 'segment')) throw new Error(`Unknown scene ${id}.`);
  const clean: SceneInputs = { ...(inputs.first ? { first: inputs.first } : {}), ...(inputs.last ? { last: inputs.last } : {}), ...(inputs.source ? { source: inputs.source, ...(inputs.sourceStrength !== undefined ? { sourceStrength: inputs.sourceStrength } : {}) } : {}), ...(inputs.refs?.length ? { refs: inputs.refs } : {}), ...(inputs.refmods?.length ? { refmods: inputs.refmods } : {}) };
  const p = sceneInputsProblem(clean);
  if (p) throw new Error(`These scene inputs cannot be kept: ${p}.`);
  return reviseItem(m, id, { inputs: Object.keys(clean).length ? clean : undefined });
}
export type SceneTransition = 'seamless' | 'cut' | 'blend';
/** How the film goes into a scene (never the first): seamless (H3 continues the previous take), a hard cut, or a crossfade. */
export const transitionOf = (i: MovieItem): SceneTransition => i.continuous ? 'seamless' : i.blend ? 'blend' : 'cut';
/**
 * Sets the transition into a scene. Seamless ↔ not seamless changes how the scene is generated (a new revision, the scene must be made
 * again); cut ↔ blend or another blend length only changes the stitching, so only the film (and the scored film) go outdated.
 */
export function setTransition(m: MovieManifest, id: string, kind: SceneTransition, seconds: number = BLEND_DEFAULT): MovieManifest {
  const scenes = m.items.filter(i => i.kind === 'segment'), cur = scenes.find(i => i.id === id);
  if (!cur) throw new Error(`Unknown scene ${id}.`);
  if (scenes[0]?.id === id) throw new Error('The first scene has no transition.');
  if (kind === 'seamless' && (sceneFamily(m, cur) || familyAt(m, scenes.indexOf(cur) - 1))) throw new Error('Only two MiniMax H3 scenes can be joined seamlessly.');
  const blend = kind === 'blend' ? Math.min(BLEND_LIMITS[1], Math.max(BLEND_LIMITS[0], seconds)) : undefined;
  if ((kind === 'seamless') !== !!cur.continuous) return reviseItem(m, id, { continuous: kind === 'seamless', blend }, true);
  if (blend === cur.blend) return m;
  const stale = new Set(downstream(m, id));
  return { ...m, items: m.items.map(i => i.id === id ? { ...i, blend } : stale.has(i.id) && i.state === 'done' && (i.kind === 'assemble' || i.kind === 'score') ? { ...i, state: 'stale' as const } : i) };
}
/**
 * Sets a scene's length; the movie's length follows the sum of the scenes. While a length is typed, `from` is the movie before the first
 * key: scenes that only the values in between outdated (10, 1, 10) are made again, so what counts is where they start in the end.
 */
export function setSceneSeconds(m: MovieManifest, id: string, seconds: number, from: MovieManifest = m): MovieManifest {
  const was = new Map(from.id === m.id ? from.items.map(i => [i.id, i]) : []);
  const same = (i: MovieItem, b?: MovieItem) => b?.state === 'done' && b.revision === i.revision && b.revisions.at(-1)?.result?.outputId === i.revisions.at(-1)?.result?.outputId;
  const back = from === m ? m : { ...m, items: m.items.map(i => i.kind === 'segment' && i.state === 'stale' && same(i, was.get(i.id)) ? { ...i, state: 'done' as const } : i) };
  return staleMovedScenes(from.id === m.id ? from : m, withTotal(reviseItem(back, id, { seconds })));
}

export function newItem(id: string, kind: MovieItemKind, title: string, deps: string[] = [], text = '', extra: Pick<MovieItem, 'seconds' | 'continuous'> = {}): MovieItem {
  return { id, kind, title, deps, state: 'planned', text, revision: 1, revisions: [{ n: 1, text }], ...extra };
}

/** All items that (transitively) depend on `id`, in manifest order. A continuous segment also depends on the segment before it. */
export function downstream(m: MovieManifest, id: string): string[] {
  const segs = m.items.filter(i => i.kind === 'segment');
  const reverse = new Map<string, string[]>();
  const link = (from: string, to: string) => reverse.set(from, [...(reverse.get(from) ?? []), to]);
  for (const i of m.items) for (const d of i.deps) link(d, i.id);
  segs.forEach((s, n) => { if (n > 0 && s.continuous && !s.deps.includes(segs[n - 1].id)) link(segs[n - 1].id, s.id); });
  const seen = new Set<string>(), queue = [id];
  while (queue.length) for (const next of reverse.get(queue.pop()!) ?? []) if (!seen.has(next)) { seen.add(next); queue.push(next); }
  return m.items.filter(i => seen.has(i.id)).map(i => i.id);
}

/** A bounded rerun plan: what recomputes freely, what is locked and needs an explicit approval, what stays untouched. */
export interface RerunPlan { changed: string; rerun: string[]; needsApproval: string[]; untouched: string[] }
export function rerunPlan(m: MovieManifest, id: string): RerunPlan {
  const down = new Set(downstream(m, id));
  const rerun: string[] = [], needsApproval: string[] = [], untouched: string[] = [];
  for (const i of m.items) {
    if (i.id === id) continue;
    if (!down.has(i.id)) untouched.push(i.id);
    else (i.locked ? needsApproval : rerun).push(i.id);
  }
  return { changed: id, rerun, needsApproval, untouched };
}

const replaceItem = (m: MovieManifest, id: string, f: (i: MovieItem) => MovieItem): MovieManifest => {
  if (!m.items.some(i => i.id === id)) throw new Error(`Unknown movie item ${id}.`);
  return { ...m, items: m.items.map(i => i.id === id ? f(i) : i) };
};
/**
 * Edits an item's text as a new revision (the old text and result stay in `revisions`) and marks every downstream item stale.
 * Locked downstream items are marked stale too but are listed by `rerunPlan` as needing approval. A locked item itself refuses the edit
 * unless `force` is set. Returns the new manifest; the input is not mutated.
 */
export function editItem(m: MovieManifest, id: string, text: string, force = false): MovieManifest {
  const cur = m.items.find(i => i.id === id);
  if (!cur) throw new Error(`Unknown movie item ${id}.`);
  if (cur.locked && !force) throw new Error(`${cur.title || id} is locked; unlock it or approve the change first.`);
  if (text === cur.text) return m;
  const stale = new Set(downstream(m, id));
  const next = replaceItem(m, id, i => {
    const n = i.revision + 1;
    return { ...i, text, ...(i.draft !== undefined ? { draft: undefined, forgedFrom: undefined } : {}), revision: n, state: 'planned', revisions: [...i.revisions, { n, text }].slice(-MOVIE_LIMITS.revisions) };
  });
  return { ...next, items: next.items.map(i => stale.has(i.id) && i.state === 'done' ? { ...i, state: 'stale' } : i) };
}
/**
 * Applies a patch (text, deps, seconds, continuity, dialogue, …) as one new revision when anything actually changes, and stales what was
 * built from the item. Returns the same manifest for an empty change. Locked items refuse unless `force`.
 */
export function reviseItem(m: MovieManifest, id: string, patch: Partial<Omit<MovieItem, 'id' | 'kind' | 'revision' | 'revisions' | 'state'>>, force = false): MovieManifest {
  const cur = m.items.find(i => i.id === id);
  if (!cur) throw new Error(`Unknown movie item ${id}.`);
  const changed = (Object.keys(patch) as (keyof typeof patch)[]).filter(k => JSON.stringify(patch[k]) !== JSON.stringify(cur[k]));
  if (!changed.length) return m;
  if (cur.locked && !force) throw new Error(`${cur.title || id} is locked; unlock it or approve the change first.`);
  if (changed.includes('dialogue') && cur.dialogue?.some(line => line.locked &&
    !patch.dialogue?.some(candidate => candidate.id === line.id && JSON.stringify(candidate) === JSON.stringify(line))) && !force) {
    throw new Error('Unlock the dialogue before changing or removing it.');
  }
  const stale = new Set(downstream(m, id));
  const text = patch.text ?? cur.text, n = cur.revision + 1;
  return { ...m, items: m.items.map(i => i.id === id
    ? { ...i, ...patch, text, revision: n, state: 'planned' as const, revisions: [...i.revisions, { n, text }].slice(-MOVIE_LIMITS.revisions) }
    : stale.has(i.id) && i.state === 'done' ? { ...i, state: 'stale' as const } : i) };
}
/** Items whose recorded clip is gone from disk go back to *not made* (the old result stays in the revision history) and what was built from them becomes stale. */
export function markResultsMissing(m: MovieManifest, ids: readonly string[]): MovieManifest {
  const gone = new Set(ids), stale = new Set(ids.flatMap(id => downstream(m, id)));
  return { ...m, items: m.items.map(i => gone.has(i.id) && i.state === 'done' ? { ...i, state: 'planned' as const } : stale.has(i.id) && !gone.has(i.id) && i.state === 'done' ? { ...i, state: 'stale' as const } : i) };
}
/** Changes the movie's render settings (Steps/CFG clamped to Generate's bounds; `undefined` clears a value). Not a revision: settings apply to shots made from now on. */
export function setRender(m: MovieManifest, patch: Partial<MovieRender>): MovieManifest {
  const cur: MovieRender = { source: 'movie', ...m.render };
  const next: MovieRender = { ...cur, ...patch };
  for (const k of Object.keys(next) as (keyof MovieRender)[]) if (next[k] === undefined) delete next[k];
  if (next.steps !== undefined) next.steps = Math.round(Math.min(SAMPLING_LIMITS.steps[1], Math.max(SAMPLING_LIMITS.steps[0], next.steps)));
  if (next.cfg !== undefined) next.cfg = Math.min(SAMPLING_LIMITS.cfg[1], Math.max(SAMPLING_LIMITS.cfg[0], next.cfg));
  return { ...m, render: next };
}
/** Sets (or clears with an empty object) a shot's own Steps/CFG; a revision, so a made shot goes outdated. */
export function setShotSampling(m: MovieManifest, id: string, sampling: ShotSampling): MovieManifest {
  if (!m.items.some(i => i.id === id && i.kind === 'segment')) throw new Error(`Unknown shot ${id}.`);
  const s: ShotSampling = {};
  if (sampling.steps !== undefined && Number.isFinite(sampling.steps)) s.steps = Math.round(Math.min(SAMPLING_LIMITS.steps[1], Math.max(SAMPLING_LIMITS.steps[0], sampling.steps)));
  if (sampling.cfg !== undefined && Number.isFinite(sampling.cfg)) s.cfg = Math.min(SAMPLING_LIMITS.cfg[1], Math.max(SAMPLING_LIMITS.cfg[0], sampling.cfg));
  return reviseItem(m, id, { sampling: Object.keys(s).length ? s : undefined });
}
/**
 * Sets (or clears, with null) a shot's own model; a revision, so the shot and what follows it go outdated. `family` names a model that is
 * not MiniMax H3. Another family drops the shot's Steps/CFG, and between H3 and LTX also its LoRAs, its references and source clip (an H3
 * reference shows who or what is meant, an LTX one is a keyframe) and its seamless joins; first and last frame stay.
 */
export function setShotModel(m: MovieManifest, id: string, model: string | null, family?: SceneFamily): MovieManifest {
  const cur = m.items.find(i => i.id === id && i.kind === 'segment');
  if (!cur) throw new Error(`Unknown shot ${id}.`);
  const was = sceneFamily(m, cur), own = model ? family : undefined, now = model ? family : m.render?.family;
  const { first, last } = cur.inputs ?? {}, frames = first || last ? { ...(first ? { first } : {}), ...(last ? { last } : {}) } : undefined;
  const changed = cutForeignSeams(reviseItem(m, id, { model: model ?? undefined, family: own, ...(now !== was ? { sampling: undefined, ...(cur.draft !== undefined ? { text: cur.draft, forged: undefined, draft: undefined, forgedFrom: undefined } : {}) } : {}), ...(!now !== !was ? { loras: undefined, dials: undefined, inputs: frames } : {}) }));
  // Back to H3, the media kept in every scene return to this one.
  return was && !now ? ensureEverywhere(changed, i => i.id === id).movie : changed;
}
/**
 * The movie's default video model. Its Steps/CFG belong to it and start afresh. When the family changes, scenes that follow the default
 * change with it like `setShotModel` does; made and locked ones keep what they were made with, as their own model (`previous`: the
 * default model's name until now).
 */
export function setMovieModel(m: MovieManifest, model: string, family?: SceneFamily, previous?: string): MovieManifest {
  const old = m.render?.family;
  // LoRAs fit one kind of model only.
  const next = setRender(m, { model, family, steps: undefined, cfg: undefined, ...(!family !== !old ? { loras: undefined } : {}) });
  if (family === old) return next;
  const follows = new Set(m.items.filter(i => i.kind === 'segment' && !i.model).map(i => i.id));
  const kept = (i: MovieItem) => !!previous && (!!i.locked || i.state === 'done');
  let out: MovieManifest = { ...next, items: next.items.map(i => follows.has(i.id) && kept(i) ? { ...i, model: previous!, ...(old ? { family: old } : {}) } : i) };
  const changed = m.items.filter(i => follows.has(i.id) && !kept(i)).map(i => i.id);
  for (const id of changed) {
    const { first, last } = out.items.find(i => i.id === id)!.inputs ?? {};
    out = reviseItem(out, id, { sampling: undefined, ...(!family !== !old ? { loras: undefined, dials: undefined, inputs: first || last ? { ...(first ? { first } : {}), ...(last ? { last } : {}) } : undefined } : {}) }, true);
  }
  out = cutForeignSeams(out);
  return old && !family ? ensureEverywhere(out, i => changed.includes(i.id)).movie : out;
}
/** Only MiniMax H3 continues a take, and only its own: a seamless join next to a scene of another family becomes a cut. */
export function cutForeignSeams(m: MovieManifest): MovieManifest {
  const scenes = m.items.filter(i => i.kind === 'segment');
  return scenes.reduce((out, s, n) => s.continuous && (sceneFamily(m, s) || (n > 0 && familyAt(m, n - 1))) ? reviseItem(out, s.id, { continuous: false }, true) : out, m);
}
/** A list without what the manifest cannot hold (unknown keys, more than eight, a name twice). */
const cleanRefmods = (list: readonly SceneRefMod[]): SceneRefMod[] => list.filter((r, n) => list.findIndex(x => x.name === r.name) === n).slice(0, MOVIE_LIMITS.refmods)
  .map(r => ({ name: r.name, strength: Math.min(1, Math.max(0.01, Number.isFinite(r.strength) ? r.strength : 1)), description: r.description.slice(0, MOVIE_LIMITS.refmodText), ...(r.kinds?.length ? { kinds: r.kinds } : {}) }));
/** Validates a RefMod list and refuses anything the manifest cannot hold, mirroring `movie_store.rs`. */
function checkedRefmods(list: readonly SceneRefMod[]): SceneRefMod[] {
  if (new Set(list.map(r => r.name)).size > MOVIE_LIMITS.refmods) throw new Error('A movie or scene needs at most eight distinct, valid RefMods.');
  for (const r of list) {
    if (typeof r.name !== 'string' || r.name.length < 1 || r.name.length > 300 || r.name.includes('\0')) throw new Error('A movie or scene needs at most eight distinct, valid RefMods.');
    if (typeof r.strength !== 'number' || !Number.isFinite(r.strength) || r.strength <= 0 || r.strength > 1) throw new Error('A movie or scene needs at most eight distinct, valid RefMods.');
    if (typeof r.description !== 'string' || r.description.length > MOVIE_LIMITS.refmodText) throw new Error('A movie or scene needs at most eight distinct, valid RefMods.');
    if (r.kinds && (r.kinds.length > 3 || r.kinds.some(k => k !== 'image' && k !== 'video' && k !== 'audio'))) throw new Error('A movie or scene needs at most eight distinct, valid RefMods.');
  }
  return list.map(r => ({ name: r.name, strength: r.strength, description: r.description, ...(r.kinds?.length ? { kinds: r.kinds } : {}) }));
}
/** The RefMods of every scene. Like the other movie-wide settings they count for scenes made from now on: made scenes stay made. */
export function setMovieRefmods(m: MovieManifest, list: readonly SceneRefMod[]): MovieManifest {
  const { refmods: _old, ...rest } = m, refmods = checkedRefmods(list);
  return refmods.length ? { ...rest, refmods } : rest;
}
/** A scene's own RefMods, beside its references. A scene with frames refuses them, as in Generate. */
export const setSceneRefmods = (m: MovieManifest, id: string, list: readonly SceneRefMod[]): MovieManifest =>
  setSceneInputs(m, id, { ...m.items.find(i => i.id === id)?.inputs, refmods: checkedRefmods(list) });
/** The dials of every MiniMax H3 scene without its own list. */
export const setMovieDials = (m: MovieManifest, dials: readonly DialRow[]): MovieManifest => setRender(m, { dials: dials.length ? dials.slice(0, DIAL_ROWS) : undefined });
/** A scene's own dials (`undefined` = the movie's again, an empty list = none); a revision, so a made scene goes outdated. */
export function setSceneDials(m: MovieManifest, id: string, dials: readonly DialRow[] | undefined): MovieManifest {
  if (!m.items.some(i => i.id === id && i.kind === 'segment')) throw new Error(`Unknown shot ${id}.`);
  return reviseItem(m, id, { dials: dials?.slice(0, DIAL_ROWS) });
}
/** The dials a scene is made with: its own list, else the movie's; LTX has none. */
export const sceneDials = (m: MovieManifest, scene: Pick<MovieItem, 'model' | 'family' | 'dials'>): DialRow[] => sceneFamily(m, scene) ? [] : scene.dials ?? m.render?.dials ?? [];
/** Remembers how long the chosen track is (nothing goes stale: it only steers the planning). */
export const setFileSeconds = (m: MovieManifest, path: string, seconds: number): MovieManifest =>
  !(seconds > 0) || !m.items.some(i => i.kind === 'music' && i.file === path && i.fileSeconds !== seconds) ? m : { ...m, items: m.items.map(i => i.kind === 'music' ? { ...i, fileSeconds: seconds } : i) };
/** Length of a track the user brought themselves (a generated one follows the film instead), while the film gets music. */
export const ownTrackSeconds = (m: MovieManifest): number | undefined => { const mu = hasKind(m, 'music'); return musicOn(m) && mu?.file && !generatedTrack(mu) ? mu.fileSeconds : undefined; };
function cleanLoras(loras: readonly MovieLora[]): MovieLora[] {
  const seen = new Set<string>(), clean: MovieLora[] = [];
  for (const l of loras) {
    if (seen.has(l.name) || clean.length >= MOVIE_LIMITS.loras || !Number.isFinite(l.strength)) continue;
    seen.add(l.name); clean.push({ name: l.name, strength: Math.min(LORA_STRENGTH[1], Math.max(LORA_STRENGTH[0], l.strength)), ...(l.trigger ? { trigger: l.trigger.slice(0, LORA_TRIGGER_CHARS) } : {}) });
  }
  return clean;
}
/** LoRAs for every scene (an empty list clears them). Like the size, they do not make finished scenes outdated. */
export const setMovieLoras = (m: MovieManifest, loras: readonly MovieLora[]): MovieManifest => { const list = cleanLoras(loras); return setRender(m, { loras: list.length ? list : undefined }); };
/** The movie's LoRAs as they reach a scene: only one made with the same kind of model, and without those the scene sets itself. */
export const movieLorasFor = (m: MovieManifest, scene: MovieItem): MovieLora[] => !sceneFamily(m, scene) === !m.render?.family ? (m.render?.loras ?? []).filter(l => !scene.loras?.some(x => x.name === l.name)) : [];
/** The LoRAs a scene is made with: the movie's, then its own; strength 0 switches one off. */
export const sceneLoras = (m: MovieManifest, scene: MovieItem): MovieLora[] => [...movieLorasFor(m, scene), ...(scene.loras ?? [])].filter(l => l.strength !== 0);
/** Replaces a shot's or the music item's LoRAs (no repeats, strength clamped to the limits); an empty list clears them. */
export function setShotLoras(m: MovieManifest, id: string, loras: readonly MovieLora[]): MovieManifest {
  if (!m.items.some(i => i.id === id && (i.kind === 'segment' || i.kind === 'music'))) throw new Error(`Unknown shot ${id}.`);
  const clean = cleanLoras(loras);
  return reviseItem(m, id, { loras: clean.length ? clean : undefined });
}
const hasKind = (m: MovieManifest, kind: MovieItemKind) => m.items.find(i => i.kind === kind);
/** Whether the film gets music (*Add music to the film* in step 1). Off — also for movies from before the switch — means no track is made or mixed. */
export const musicOn = (m: MovieManifest): boolean => !!hasKind(m, 'music')?.enabled;
/** The lyrics that are actually sung: only for a song (`vocals`); instrumental music never sends the kept lyrics. */
export const sungLyrics = (item: MovieItem | undefined): string => item?.vocals ? item.lyrics?.trim() ?? '' : '';
/** A track Movie Maker generated itself (not a file you chose): it is made again when its settings changed. */
export const generatedTrack = (item: MovieItem | undefined): boolean => !!item?.file && item.revisions.some(r => r.result?.outputId === item.file);
/** Adds the score item (film + music → scored film) once the movie has both a final item and a music item. */
function ensureScore(m: MovieManifest): MovieManifest {
  const final = m.items.find(i => i.id === 'final'), music = hasKind(m, 'music');
  if (!final || !music || hasKind(m, 'score')) return m;
  return { ...m, items: [...m.items, { ...newItem('score', 'score', 'Scored film', ['final', music.id]), mix: { ...DEFAULT_MIX } }] };
}
/** Sets (or clears, with null) the music track; creates the music item on first use. Changing it makes the scored film outdated. */
export function setMusicFile(m: MovieManifest, path: string | null): MovieManifest {
  let next = m;
  if (!hasKind(next, 'music')) next = { ...next, items: [...next.items, newItem('music', 'music', 'Music', ['brief'])] };
  // Choosing a track is asking for music: the film gets it (switched on); removing it leaves the switch as it is.
  next = reviseItem(next, hasKind(next, 'music')!.id, { file: path ?? undefined, ...(path !== hasKind(next, 'music')!.file ? { timed: undefined, fileSeconds: undefined } : {}), ...(path ? { enabled: true as const } : {}) }, true);
  return staleMusicScenes(m, ensureScore(next));
}
/** Changes mix settings (clamped to the limits); the scored film becomes outdated. Needs the score item. */
export function setMix(m: MovieManifest, patch: Partial<MovieMix>): MovieManifest {
  const score = hasKind(m, 'score');
  if (!score) throw new Error('Choose a music file for the film first.');
  const clamp = (n: number, [lo, hi]: readonly [number, number]) => Math.min(hi, Math.max(lo, n));
  const cur = score.mix ?? DEFAULT_MIX;
  const mix: MovieMix = {
    mode: patch.mode ?? cur.mode,
    levelDb: patch.levelDb !== undefined && Number.isFinite(patch.levelDb) ? clamp(patch.levelDb, MIX_LIMITS.levelDb) : cur.levelDb,
    duckDb: patch.duckDb !== undefined && Number.isFinite(patch.duckDb) ? clamp(patch.duckDb, MIX_LIMITS.duckDb) : cur.duckDb,
    fadeSeconds: patch.fadeSeconds !== undefined && Number.isFinite(patch.fadeSeconds) ? clamp(patch.fadeSeconds, MIX_LIMITS.fadeSeconds) : cur.fadeSeconds,
  };
  return staleMusicScenes(m, reviseItem(m, score.id, { mix }, true));
}
/** Records a finished result on the current revision and marks the item done (a *Remake* mark is fulfilled by it). */
export function completeItem(m: MovieManifest, id: string, result: MovieResult): MovieManifest {
  const cur = m.items.find(i => i.id === id);
  const before = cur?.revisions.find(r => r.n === cur.revision)?.result?.outputId;
  const next = replaceItem(m, id, ({ remake: _r, ...i }) => ({ ...i, state: 'done', revisions: i.revisions.map(r => r.n === i.revision ? { ...r, result } : r) }));
  // A remade item (a new clip for the same text) outdates what was built from the old one, e.g. the stitched film.
  if (before === undefined || before === result.outputId) return next;
  const stale = new Set(downstream(next, id));
  return { ...next, items: next.items.map(i => stale.has(i.id) && i.state === 'done' ? { ...i, state: 'stale' as const } : i) };
}
export const failItem = (m: MovieManifest, id: string): MovieManifest => replaceItem(m, id, i => ({ ...i, state: 'failed' }));
export const setLocked = (m: MovieManifest, id: string, locked: boolean): MovieManifest => replaceItem(m, id, i => ({ ...i, locked }));
/** Returns an item to an earlier revision's text (as a new revision, so history only grows); its old result is not reused silently. */
export function restoreRevision(m: MovieManifest, id: string, n: number): MovieManifest {
  const cur = m.items.find(i => i.id === id), old = cur?.revisions.find(r => r.n === n);
  if (!cur || !old) throw new Error(`Item ${id} has no revision ${n}.`);
  return editItem(m, id, old.text, true);
}
/** Items to run next: planned or stale or failed, every dependency done, in manifest order. Stale locked items wait for approval. */
export function readyItems(m: MovieManifest, approved: ReadonlySet<string> = new Set()): string[] {
  const state = new Map(m.items.map(i => [i.id, i.state]));
  const segs = m.items.filter(i => i.kind === 'segment');
  return m.items.filter(i => {
    if (i.state === 'done') return false;
    if (i.locked && i.state === 'stale' && !approved.has(i.id)) return false;
    if (i.deps.some(d => state.get(d) !== 'done')) return false;
    const n = segs.findIndex(s => s.id === i.id);
    return !(n > 0 && i.continuous && state.get(segs[n - 1].id) !== 'done');
  }).map(i => i.id);
}

// --- duration arithmetic ---------------------------------------------------------------------------------------------------------

export interface SegmentLimits {
  /** Shortest and longest segment a model accepts, in seconds. */
  min: number; max: number;
  /** Granularity of segment lengths in seconds (0.1 by default). */
  step?: number;
  /** Seconds of each continued segment that repeat the end of the one before (0 for hard cuts). */
  overlap?: number;
}
export type SegmentPlan =
  | { ok: true; seconds: number[]; total: number }
  | { ok: false; reason: string; nearest?: { seconds: number[]; total: number } };

/**
 * Splits `target` seconds into the fewest segments within the limits so that the *delivered* length (sum of segments minus the overlap
 * repeated by every continued segment) equals the target exactly on the step grid. Integer arithmetic avoids float drift.
 * When it is unattainable the answer says why and offers the nearest attainable total instead of silently rounding.
 */
export function planSegments(target: number, limits: SegmentLimits): SegmentPlan {
  const step = limits.step ?? 0.1;
  const q = (x: number) => Math.round(x / step);
  const bad = [target, limits.min, limits.max, step, limits.overlap ?? 0].some(x => !Number.isFinite(x) || x < 0);
  if (bad || !(target > 0) || !(step > 0) || !(limits.min > 0) || limits.max < limits.min) return { ok: false, reason: 'The target length and the segment limits must be positive numbers with min ≤ max.' };
  const eps = 1e-9, T = q(target), ov = q(limits.overlap ?? 0);
  // A limit between two grid points rounds inwards, so a layout never exceeds what the model accepts.
  const lo = Math.ceil(limits.min / step - eps), hi = Math.floor(limits.max / step + eps);
  if (hi < lo) return { ok: false, reason: `No ${step}s step lies between ${limits.min}s and ${limits.max}s.` };
  if (ov >= lo) return { ok: false, reason: 'The overlap must be shorter than the shortest segment.' };
  const to = (xs: number[]) => xs.map(x => Math.round(x * step * 1e6) / 1e6);
  const split = (raw: number, n: number) => Array.from({ length: n }, (_, i) => Math.floor(raw / n) + (i < raw % n ? 1 : 0));
  const MAX_N = 200;
  let nearest: { n: number; delivered: number } | undefined;
  for (let n = 1; n <= MAX_N; n++) {
    const sub = ov * (n - 1), min = n * lo - sub, max = n * hi - sub;
    if (T >= min && T <= max) {
      const seconds = to(split(T + sub, n)), total = to([T])[0];
      return Math.abs(T * step - target) > step * 1e-6
        ? { ok: false, reason: `${target}s is not a multiple of the ${step}s step; the nearest attainable length is ${total}s.`, nearest: { seconds, total } }
        : { ok: true, seconds, total };
    }
    for (const d of [min, max]) if (d > 0 && (!nearest || Math.abs(d - T) < Math.abs(nearest.delivered - T))) nearest = { n, delivered: d };
    if (min > T && n > 1) break;
  }
  if (!nearest) return { ok: false, reason: 'No segment layout fits these limits.' };
  const raw = nearest.delivered + ov * (nearest.n - 1);
  const seconds = to(split(raw, nearest.n));
  return { ok: false, reason: `Exactly ${target}s cannot be built from ${limits.min}–${limits.max}s segments${ov ? ` with ${limits.overlap}s overlap` : ''} on a ${step}s grid; the nearest is ${to([nearest.delivered])[0]}s.`, nearest: { seconds, total: to([nearest.delivered])[0] } };
}
/** Delivered length of the manifest's segments: the sum of their seconds minus the overlap repeated by each continued segment. */
export function deliveredSeconds(m: MovieManifest, overlap = 0): number {
  const segs = m.items.filter(i => i.kind === 'segment');
  const q = (x: number) => Math.round(x * 1000);
  const total = segs.reduce((a, s, n) => a + q(s.seconds ?? 0) - (n > 0 && s.continuous ? q(overlap) : 0), 0);
  return total / 1000;
}

export function lockMovieLine(m: MovieManifest, sceneId: string, lineId: string, locked: boolean): MovieManifest {
  const scene = m.items.find(item => item.id === sceneId);
  if (!scene || scene.locked || !scene.dialogue?.some(line => line.id === lineId)) return m;
  return reviseItem(m, sceneId, { dialogue: scene.dialogue.map(line => line.id !== lineId ? line : { ...line, locked: locked ? true : undefined }) }, true);
}

export function assignMovieIdentity(m: MovieManifest, path: string, characterId?: string): MovieManifest {
  if (characterId && !movieCast(m).some(person => person.id === characterId)) throw new Error('Unknown movie identity.');
  const used = scenesUsing(m, path);
  if (m.items.some(scene => used.includes(scene.id) && scene.locked)) throw new Error('Unlock the scene before changing its reference identity.');
  let next = { ...m, media: m.media?.map(file => file.path === path ? { ...file, characterId } : file) };
  // The result and downstream film must become stale even when the file path stays the same.
  if (m.media?.find(file => file.path === path)?.characterId !== characterId) {
    const stale = new Set(used.flatMap(id => [id, ...downstream(m, id)]));
    next = { ...next, items: next.items.map(item => stale.has(item.id) && item.state === 'done' ? { ...item, state: 'stale' } : item) };
  }
  return next;
}

/**
 * Gives a RefMod bundle to a character identity (or takes it away). Adapted to this manifest: main has no `activeCast` on scenes and no
 * `characterId` on pool media, so scenes are found through their RefMods and their dialogue (by `characterId` or speaker name).
 */
export function assignMovieRefmod(m: MovieManifest, name: string, characterId?: string): MovieManifest {
  if (characterId && !movieCast(m).some(person => person.id === characterId)) throw new Error('Unknown movie identity.');
  const cast = movieCast(m);
  const old = cast.find(person => person.refmods?.includes(name))?.id;
  if (old === characterId) return m;
  const project = m.refmods?.some(mod => mod.name === name);
  const uses = m.items.filter(scene => scene.kind === 'segment' && (project || scene.inputs?.refmods?.some(mod => mod.name === name) ||
    [old, characterId].some(id => id && scene.dialogue?.some(line => line.characterId === id || line.speaker === cast.find(p => p.id === id)?.name))));
  if (uses.some(scene => scene.locked)) throw new Error('Unlock the scene before changing its RefMod identity.');
  const stale = new Set(uses.flatMap(scene => [scene.id, ...downstream(m, scene.id)]));
  return { ...m, characters: undefined, cast: cast.map(person => {
    const refmods = (person.refmods ?? []).filter(mod => mod !== name);
    if (person.id === characterId) refmods.push(name);
    return { ...person, refmods: refmods.length ? refmods : undefined };
  }), items: m.items.map(item => stale.has(item.id) && item.state === 'done' ? { ...item, state: 'stale' } : item) };
}
