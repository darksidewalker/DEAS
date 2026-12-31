/**
 * Movie Maker segment stage (UX-22d4a): turns one planned shot into an ordinary MiniMax H3 draft for Generate — text-to-video, or
 * REF2VA with the shot's cast pictures as references — and records the finished clip on the manifest. Only shots that start a new take
 * (a cut) are handled; continued shots need H3 Continuity and are reported as not supported yet. Nothing here runs anything.
 */
import { movieFileStem } from './movieManifest.ts';
import { completeItem, failItem, sceneDials, sceneFamily, sceneLoras, songMode, MOVIE_LIMITS, type MovieItem, type MovieManifest, type SceneInputs, type SceneRefMod } from './movieManifest.ts';
import { movieCast } from './movieManifest.ts';
import { chains, firstTakeFrames, extensionFrames } from './movieChains.ts';
import { fingerprint } from './movieOutlineRewrite.ts';
import { videoFrames } from './videoIntent.ts';
import { boundDirector, directorInputs, validateBoundPrompt, movieDirectorTake, type MovieDirectorTake } from './movieDirector.ts';
import { actualSeconds } from './movieStory.ts';
import { singsIn, sungLines } from './movieSong.ts';
import type { WizardHandoff, WizardPicture } from './wizards.ts';
import { renderCanvas, renderSampling } from './movieRender.ts';
import { applyRefPrefill, refPrefill, type PrefillItem } from './h3Prompt.ts';

/** The video family every Movie Maker shot is made with. */
export const SHOT_FAMILY = 'minimax-h3';

export const H3_REFERENCE_LIMIT = 12;
const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;

/** How a scene's inputs go to Generate: its frames (I2VA/FL2VA) or its references (REF2VA) with every Director option, as Generate holds them. */
export interface SceneHandoffParts { pipeline: 't2v' | 'i2v' | 'v2v' | 'ref2v'; frames?: NonNullable<WizardHandoff['frames']>; videoRefs?: NonNullable<WizardHandoff['videoRefs']>; source?: WizardPicture; sourceStrength?: number }
/** The references of a take: those of all its scenes, each file once. */
/** Preserve first-use order and coalesce the same shared file only when its media and trim agree. */
function takeRefs(scenes: readonly MovieItem[]) {
  const refs = new Map<string, NonNullable<SceneInputs['refs']>[number]>();
  let conflict = false;
  for (const ref of scenes.flatMap(scene => scene.inputs?.refs ?? [])) {
    const key = JSON.stringify([ref.path, ref.mediaMode]);
    const previous = refs.get(key);
    if (!previous) refs.set(key, ref);
    else if (previous.media !== ref.media || (ref.media !== 'image' &&
      ((previous.trimStart ?? 0) !== (ref.trimStart ?? 0) || (previous.trimEnd ?? previous.sourceDuration) !== (ref.trimEnd ?? ref.sourceDuration)))) conflict = true;
  }
  return { combined: [...refs.values()], conflict };
}
/** Pipeline and inputs from the scenes' inputs. The chain shares each identical reference once. */
export function sceneParts(scenes: MovieItem[], toSrc: (path: string) => string, refmods: readonly SceneRefMod[] = []): SceneHandoffParts | { blocked: string; detail?: string } {
  const pic = (x: { path: string }): WizardPicture => ({ name: fileName(x.path), path: x.path, src: toSrc(x.path) });
  const first = scenes[0]?.inputs;
  const { combined, conflict } = takeRefs(scenes);
  if (conflict) return { blocked: 'wizards.movie.shot.chainProblem', detail: 'Each shared reference needs one media kind and the same trim throughout a seamless chain.' };
  const frames = first?.first || first?.last ? { ...(first.first ? { first: pic(first.first) } : {}), ...(first.last ? { last: pic(first.last) } : {}) } : undefined;
  // MiniMax H3 does not mix frames with references (`family.video.mixReferences`); the scene editor keeps them apart, a chain could join them.
  if ((combined.length || refmods.length) && frames) return { blocked: 'wizards.movie.shot.mixedInputs' };
  if (combined.length > H3_REFERENCE_LIMIT) return { blocked: 'wizards.movie.shot.tooManyRefs' };
  if (combined.length || refmods.length) return { pipeline: 'ref2v', ...(combined.length ? { videoRefs: combined.map(r => ({ ...r, name: fileName(r.path), src: toSrc(r.path) })) } : {}) };
  if (first?.source) return { pipeline: 'v2v', source: pic(first.source), ...(frames ? { frames } : {}) };
  return frames ? { pipeline: 'i2v', frames } : { pipeline: 't2v' };
}
/**
 * The RefMods of a take, in slot order: those of its scenes (a chain passes all of them), then the movie's own for every scene. A scene that
 * opens or ends on a given picture takes none of the movie's: MiniMax H3 has no mode for both.
 */
export function takeRefmods(m: MovieManifest, scenes: readonly MovieItem[]): SceneRefMod[] {
  if (!scenes.length || scenes.some(s => sceneFamily(m, s))) return [];
  const v = scenes[0].inputs, all = [...scenes.flatMap(s => s.inputs?.refmods ?? []), ...(v?.first || v?.last || v?.source ? [] : m.refmods ?? [])];
  return all.filter((r, n) => all.findIndex(x => x.name === r.name) === n);
}
const REFMOD_TAG = /<\s*refmod\s*_?\s*(\d+)(?:\s*:[^>]+)?\s*>/gi;
/** A `<RefMod n>` in a scene's text that has no RefMod behind it: the backend would refuse the take. */
export const strayRefmodTag = (m: MovieManifest, shot: MovieItem): string | undefined => {
  const count = takeRefmods(m, [shot]).length;
  return sceneFamily(m, shot) ? undefined : [...shot.text.matchAll(REFMOD_TAG)].find(x => Number(x[1]) < 1 || Number(x[1]) > count)?.[0];
};
/**
 * The scene's text with its RefMods named: MiniMax H3 uses a reference through its label, so each one the text does not mention gets a line.
 * `take` = the scenes made together; a chain's scenes share one list, so the numbers in a scene's text are moved to it.
 */
export function withRefmodTags(m: MovieManifest, shot: MovieItem, text: string, take: readonly MovieItem[] = [shot]): string {
  const own = takeRefmods(m, [shot]);
  if (!own.length) return text;
  const all = takeRefmods(m, take), slot = (r: SceneRefMod) => all.findIndex(x => x.name === r.name) + 1, named = new Set<number>();
  const moved = text.replace(REFMOD_TAG, (tag, n: string) => { const r = own[Number(n) - 1], k = r ? slot(r) : 0; if (k) named.add(k); return k ? `<RefMod ${k}>` : tag; });
  const lines = own.flatMap(r => { const k = slot(r), what = r.description.trim().replace(/\s+/g, ' '); return !k || named.has(k) ? [] : [`<RefMod ${k}> is a saved reference used in this video${what ? `: ${what.replace(/[.\s]+$/, '')}` : ''}.`]; });
  if (!lines.length) return moved;
  // A finished Director prompt has its own place for this.
  const head = /^[ \t]*subject_definitions:[ \t]*\n?/m.exec(moved);
  return head ? `${moved.slice(0, head.index + head[0].length)}${head[0].endsWith('\n') ? '' : '\n'}${lines.join('\n')}\n${moved.slice(head.index + head[0].length)}` : `${moved} ${lines.join(' ')}`.trim();
}
/** Whether a take shows the model something to look at: a sound reference needs that. A RefMod whose contents were not read counts. */
const hasVisual = (parts: Pick<SceneHandoffParts, 'videoRefs'>, refmods: readonly SceneRefMod[]) =>
  !!parts.videoRefs?.some(r => r.media === 'image' || (r.media === 'video' && r.mediaMode !== 'audio')) || refmods.some(r => !r.kinds?.length || r.kinds.some(k => k !== 'audio'));
/** Keyframes of one LTX scene (`jobs_video.rs`: 1–8 `ltx.keyframes`). */
export const LTX_KEYFRAME_LIMIT = 8;
/** An LTX scene's inputs: frames, keyframe pictures at their second and a source clip, all together (`family.video.mixReferences`). */
export function ltxParts(scene: MovieItem, toSrc: (path: string) => string): (SceneHandoffParts & { sourceStrength?: number }) | { blocked: string } {
  const v = scene.inputs ?? {}, refs = v.refs ?? [];
  if (refs.length > LTX_KEYFRAME_LIMIT || refs.some(r => r.media !== 'image')) return { blocked: 'wizards.movie.shot.ltxInputs' };
  const pic = (x: { path: string }): WizardPicture => ({ name: fileName(x.path), path: x.path, src: toSrc(x.path) });
  return {
    pipeline: v.source ? 'v2v' : refs.length ? 'ref2v' : v.first || v.last ? 'i2v' : 't2v',
    ...(v.first || v.last ? { frames: { ...(v.first ? { first: pic(v.first) } : {}), ...(v.last ? { last: pic(v.last) } : {}) } } : {}),
    ...(refs.length ? { videoRefs: refs.map(r => ({ ...r, strength: Math.min(1, r.strength), name: fileName(r.path), src: toSrc(r.path) })) } : {}),
    ...(v.source ? { source: pic(v.source), sourceStrength: v.sourceStrength ?? 1 } : {}),
  };
}
/** The prompt with the trigger words of its LoRAs: at the start of the first shot of an H3 prompt, else at the very start; words that are there already are left out. */
export function withTriggers(text: string, loras: readonly { trigger?: string }[]): string {
  const has = text.toLowerCase(), seen = new Set<string>();
  const words = loras.flatMap(l => (l.trigger ?? '').split(',')).map(w => w.trim()).filter(w => { const k = w.toLowerCase(), add = !!w && !has.includes(k) && !seen.has(k); seen.add(k); return add; }).join(', ');
  if (!words) return text;
  const at = /^[ \t]*(?:integrated_multimodal_description|detailed_description):\s*(?:\[Shot 1\]\s*)?/m.exec(text), start = at ? at.index + at[0].length : 0;
  return `${text.slice(0, start)}${words}. ${text.slice(start)}`;
}
/** What Generate has installed, so a shot's own model and LoRAs can be checked before anything is handed over. */
export interface ShotEnv { resolveModel: (name: string) => { name: string; path: string; /** Absent = MiniMax H3. */ family?: string } | undefined; hasLora: (name: string, family?: string) => boolean }
export type ShotBlock = { blocked: 'wizards.movie.shot.modelMissing' | 'wizards.movie.shot.loraMissing'; detail: string };
/** The model and LoRAs a shot is made with: its own model when set (it must be installed), else the default; its LoRAs must all be installed. */
export function shotSettings(shot: MovieItem, defaultModel: { name: string; path: string }, env?: ShotEnv, family: string | undefined = shot.family, given: readonly { name: string; strength: number }[] = shot.loras ?? []): { model: { name: string; path: string }; loras: { name: string; strength: number }[] } | ShotBlock {
  let model = defaultModel;
  if (shot.model) {
    const own = env?.resolveModel(shot.model);
    if (env && (!own || (own.family ?? SHOT_FAMILY) !== (shot.family ?? SHOT_FAMILY))) return { blocked: 'wizards.movie.shot.modelMissing', detail: shot.model };
    if (own) model = { name: own.name, path: own.path };
  }
  const loras = given.map(l => ({ name: l.name, strength: l.strength }));
  const gone = env ? loras.find(l => !env.hasLora(l.name, family)) : undefined;
  if (gone) return { blocked: 'wizards.movie.shot.loraMissing', detail: gone.name };
  return { model, loras };
}
/** Where a shot starts in the finished film: the made length of every shot before it (a continued shot counts its whole-17-frame extension). */
export function shotOffset(m: MovieManifest, shotId: string): number {
  const shots = m.items.filter(i => i.kind === 'segment');
  const at = shots.findIndex(s => s.id === shotId);
  return shots.slice(0, Math.max(at, 0)).reduce((a, s, n) => a + actualSeconds(m, s, !!s.continuous && n > 0), 0);
}
export type AudioBlock = { blocked: 'wizards.movie.shot.audioNeedsPicture' | 'wizards.movie.shot.audioTrackShort' | 'wizards.movie.shot.audioNoChain' | 'wizards.movie.shot.audioClipLength'; detail?: string };
/** The music track as the shot's audio reference: its slice of the track (start = the shot's place in the film, length = the shot's seconds). Reference mode only. */
export function shotAudio(m: MovieManifest, shot: MovieItem, hasPictures: boolean, track: { path: string; seconds: number }, toSrc: (p: string) => string): { audioRef: NonNullable<WizardHandoff['audioRef']> } | AudioBlock {
  if (!hasPictures) return { blocked: 'wizards.movie.shot.audioNeedsPicture' };
  const len = shot.seconds ?? 0, start = Math.round(shotOffset(m, shot.id) * 1000) / 1000, end = Math.round((start + len) * 1000) / 1000;
  if (len < 2 || len > 15) return { blocked: 'wizards.movie.shot.audioClipLength', detail: `${len} s` };
  // The last scene of a film to a track is made a few frames longer than the track and cut to it when the film is joined.
  if (end > track.seconds + (songMode(m) ? 1e-6 : 1)) return { blocked: 'wizards.movie.shot.audioTrackShort', detail: `${track.seconds.toFixed(1)} s / ${end.toFixed(1)} s` };
  let to = Math.min(end, Math.max(start + 2, Math.floor(track.seconds * 1000) / 1000));
  // 2 to 15 s counts as the difference of two decimals: 60.02 - 45.02 is a hair more than 15.
  if (to - start > 15) to = Math.round((to - 0.001) * 1000) / 1000; else if (to - start < 2) to = Math.round((start + 2.001) * 1000) / 1000;
  return { audioRef: { name: track.path.split(/[\\/]/).pop() ?? track.path, path: track.path, src: toSrc(track.path), trimStart: start, trimEnd: to, ...(songMode(m) ? { soundtrack: true as const } : {}) } };
}
/**
 * The canvas a shot is handed over with (`movieRender.ts`): with the movie's own settings a fixed aspect becomes the exact H3 canvas of
 * that ratio at the movie's resolution choice, computed like Generate's resolution settings; `auto` hands over Generate's auto aspect with
 * that choice; with Generate's settings only the aspect goes over. Never a size Generate would not compute itself.
 */
export const movieCanvas = (m: MovieManifest) => renderCanvas(m, m.render?.family ?? SHOT_FAMILY);
export type ShotHandoff = { handoff: Omit<WizardHandoff, 'n'>; skipped: number } | { blocked: string; detail?: string };
/** The label MiniMax H3 knows the song by in a scene: sounds are counted, a clip's own before sound files. */
export const songTag = (shot: MovieItem) => `<Audio ${(shot.inputs?.refs ?? []).filter(r => r.media === 'audio' || (r.media === 'video' && r.mediaMode !== 'video')).length + 1}>`;
/** What a singing scene of a music video says about the song when no Prompt Forge wrote it. */
export function songLine(m: MovieManifest, shot: MovieItem): string {
  if (!singsIn(m, shot)) return '';
  const tag = songTag(shot), lines = sungLines(m, shot.id);
  return `The singer (S1) sings ${tag} on camera from beginning to end, the mouth clearly visible, the lips forming every word at the moment it is heard${lines.length ? `. ${lines.map(l => `At ${l.from.toFixed(1)} seconds: <d>${l.text.replace(/["“”„]/g, '')}</d>`).join(' ')}` : '.'}`;
}
/**
 * A take whose sound is the song itself says so in MiniMax H3's own terms, whoever wrote the prompt: `fully_copy` and `audio reuse`, and no
 * other sound. With `reference` H3 borrows the voice but sings in its own time (measured: up to 2 s beside the song; with `fully_copy` 0 ms).
 */
export function withCopiedSong(text: string, tag: string): string {
  if (!/^[ \t]*retention_analysis:/m.test(text)) return text;
  const section = (t: string, name: string, edit: (body: string) => string) => {
    const at = new RegExp(`(^[ \\t]*${name}:[ \\t]*\\n?)([^]*?)(?=\\n\\s*(?:${H3_SECTIONS.join('|')}):|$(?![^]))`, 'm');
    return at.test(t) ? t.replace(at, (_, head: string, body: string) => `${head}${edit(body)}`) : `${t.trimEnd()}\n\n${name}:\n${edit('')}`;
  };
  const line = `${tag}: fully_copy — the whole track is the clip's whole final soundtrack, at the same times.`, own = new RegExp(`^[ \\t]*${tag}[^\\n:]*:[^\\n]*`, 'm');
  let out = section(text, 'retention_analysis', b => own.test(b) ? b.replace(own, l => /:\s*`?fully_copy/.test(l) ? l : line) : `${b.trimEnd()}${b.trim() ? '\n' : ''}${line}`);
  out = section(out, 'summary', b => /\baudio reuse\b/.test(b) ? b : /audio reference/.test(b) ? b.replace('audio reference', 'audio reuse') : /^\s*\[/.test(b) ? b.replace(/^(\s*\[[^\]\n]*)\]/, '$1 + audio reuse]') : `[reference generation + audio reuse] ${b.trim()}`);
  out = section(out, 'overall_soundscape', () => `${tag} is the only sound of the clip; no ambience, steps or effects are added.`);
  return section(out, 'non_diegetic_music', () => 'N/A');
}
const H3_SECTIONS = ['subject_definitions', 'summary', 'retention_analysis', 'detailed_description', 'overall_soundscape', 'non_diegetic_music'] as const;
/** The six sections of a reference take for a text no Prompt Forge has written: labels, roles and retention as the Director's own prefill words them. */
function sectioned(m: MovieManifest, shot: MovieItem, text: string, take: readonly MovieItem[]): string {
  // A chain's scenes share one list of references, and the numbers count that one.
  const refs = takeRefs(take).combined, rank = { image: 0, video: 1, audio: 2 } as const, slots = { image: 0, video: 0, audio: 0 };
  const items: PrefillItem[] = [...refs].map(r => ({ type: r.media, slot: slots[r.media]++, mediaMode: r.mediaMode, description: [r.label?.replace('-', ' '), r.instructions, r.description].filter(Boolean).join('; ') })).sort((a, b) => rank[a.type] - rank[b.type]);
  const sung = singsIn(m, shot), mods = takeRefmods(m, [shot]);
  if (sung) items.push({ type: 'audio', slot: slots.audio, description: 'the song itself, copied whole as the soundtrack of the clip; the voice of the singer (S1)' });
  if (!items.length && !mods.length) return text;
  const fields = refPrefill(items, []) ?? { subject_definitions: '', summary: '[reference generation] The target video uses the saved references.', retention_analysis: '' };
  if (sung) fields.subject_definitions = fields.subject_definitions.split('\n').map(l => l.startsWith(`${songTag(shot)} `) ? `${songTag(shot)} is the song itself, copied whole as the clip's entire soundtrack from its first frame to its last, and the voice of the singer (S1).` : l).join('\n');
  mods.forEach((r, n) => { const what = r.description.trim().replace(/\s+/g, ' ').replace(/[.\s]+$/, ''); fields.subject_definitions = `${fields.subject_definitions}\n<Subject ${n + 1}> is ${what || 'what the reference shows'}, whose look comes from <RefMod ${n + 1}>.`.trim(); });
  mods.forEach((_, n) => { fields.retention_analysis = `${fields.retention_analysis}\n<Subject ${n + 1}>: fully_preserved — the look from <RefMod ${n + 1}> stays the same in every shot.`.trim(); });
  return applyRefPrefill(text, fields);
}
/** Text of the scene as the model reads it: what happens and who is in it, the state it starts from and ends in, and the spoken lines. */
export function shotPrompt(m: MovieManifest, shot: MovieItem, take: readonly MovieItem[] = [shot]): string {
  // A Prompt Forge prompt is finished: its states and lines are already written into it.
  const copied = (text: string) => singsIn(m, shot) ? withCopiedSong(text, songTag(shot)) : text;
  if (shot.forged) return copied(withRefmodTags(m, shot, shot.text.trim(), take));
  const parts = [shot.text.trim()];
  if (shot.entry?.trim()) parts.push(`At the start: ${shot.entry.trim()}`);
  for (const d of shot.dialogue ?? []) parts.push(`${d.speaker} says: "${d.line}"${d.delivery ? ` (${d.delivery})` : ''}.`);
  if (shot.exit?.trim()) parts.push(`At the end: ${shot.exit.trim()}`);
  const song = songLine(m, shot);
  if (song) parts.push(song);
  const text = parts.filter(Boolean).join(' ');
  if (sceneFamily(m, shot) || /^[ \t]*(subject_definitions|detailed_description):/m.test(text)) return copied(withRefmodTags(m, shot, text, take));
  return copied(withRefmodTags(m, shot, sectioned(m, shot, text, take), take));
}
/**
 * The hand-over for one scene. `blocked` is an i18n key. The scene's frames, source clip and references go to Generate exactly as the
 * scene editor assigned them; with none the scene is plain text-to-video. `toSrc` makes a webview URL for a path.
 */
export function structuredTakes(m: MovieManifest, shots: readonly MovieItem[], parts: SceneHandoffParts, hasTrack: boolean, durations: readonly number[]): (MovieDirectorTake | null)[] | undefined {
  if (!shots.some(shot => shot.scripted)) return;
  if (parts.pipeline !== 'ref2v' || shots.some(shot => sceneFamily(m, shot) || shot.inputs?.first || shot.inputs?.last || shot.inputs?.source) || hasTrack || songMode(m)) {
    throw new Error('Structured dialogue requires H3 reference generation without a song or an endpoint frame.');
  }
  const takes = shots.map((shot, n) => movieDirectorTake(m, shot, shots, parts.videoRefs, takeRefmods(m, [shot]), durations[n]) ?? null);
  const compiled = takes.find(take => take !== null)!;
  // Make explicit trims part of the ordinary handover. Workbench checks the
  // wire lanes against the prepared take before it uploads these files.
  parts.videoRefs = parts.videoRefs?.map((ref, n) => {
    const { trimStart, trimEnd } = compiled.media[n];
    return { ...ref, trimStart, trimEnd };
  });
  return takes;
}
interface BoundTake { take: MovieDirectorTake; seconds: number; basis: string; refs: SceneHandoffParts['videoRefs'] }
export const directorSeal = (basis: string, prompt: string) => `director-v1:${fingerprint(JSON.stringify([basis, prompt]))}`;

/** One effective input resolution for the native Forge brief, approval and Studio handoff. */
export function boundBatch(m: MovieManifest, shots: readonly MovieItem[], toSrc: (path: string) => string) {
  const movie = { ...m, cast: movieCast(m) };
  const effective = shots.map(shot => boundDirector(m, shot) ? directorInputs(movie, shot) : { scene: shot, mods: takeRefmods(m, [shot]) });
  const sceneList = effective.map(row => row.scene);
  const parts = sceneParts(sceneList, toSrc, effective.flatMap(row => row.mods));
  if ('blocked' in parts) throw new Error(parts.detail ?? 'The Director take has incompatible roles or too many shared reference files.');
  if (parts.pipeline !== 'ref2v') throw new Error('Add a visual reference to this H3 take.');
  const lanes = ['image', 'video', 'audio'];
  parts.videoRefs?.sort((a, b) => lanes.indexOf(a.media) - lanes.indexOf(b.media));
  const drafts = effective.map(({ scene, mods }, n): BoundTake | null => {
    const automatic = boundDirector(m, shots[n]);
    const seconds = (n === 0 ? firstTakeFrames(scene.seconds ?? 0) : extensionFrames(scene.seconds ?? 0)) / 24;
    const take = movieDirectorTake(movie, scene, sceneList, parts.videoRefs, mods, seconds, automatic);
    if (!take) return null;
    const previous = shots[n - 1]?.exit ?? '';
    const basis = fingerprint(JSON.stringify([take, seconds, previous, scene.inputs, m.aspect]));
    return { take, seconds, basis, refs: parts.videoRefs };
  });
  const sample = drafts.find(draft => draft !== null)!;
  parts.videoRefs = parts.videoRefs?.map((ref, n) => ({
    ...ref, trimStart: sample.take.media[n].trimStart, trimEnd: sample.take.media[n].trimEnd,
  }));
  return { parts, drafts, effective };
}

export function boundContext(m: MovieManifest, id: string): BoundTake | undefined {
  const scene = m.items.find(item => item.id === id);
  if (!scene || !boundDirector(m, scene)) return;
  const chain = chains(m).find(group => group.ids.includes(id))!;
  const shots = chain.ids.map(key => m.items.find(item => item.id === key)!);
  return boundBatch(m, shots, path => path).drafts[chain.ids.indexOf(id)]!;
}

export function approvedBoundPrompt(scene: MovieItem, bound: BoundTake): MovieDirectorTake {
  if (!scene.forged || scene.forgedFrom !== directorSeal(bound.basis, scene.text)) {
    throw new Error(scene.directorIssue || 'Validate this scene with its current identity and media bindings before Studio can prepare it.');
  }
  validateBoundPrompt(scene.text, bound.take, bound.seconds);
  return { ...bound.take, prompt: scene.text };
}
export function boundReady(m: MovieManifest, scene: MovieItem): boolean {
  if (!boundDirector(m, scene)) return true;
  try { return !!approvedBoundPrompt(scene, boundContext(m, scene.id)!); } catch { return false; }
}

export function shotHandoff(m: MovieManifest, segmentId: string, defaultModel: { name: string; path: string }, run: boolean, toSrc: (path: string) => string, env?: ShotEnv, track?: { path: string; seconds: number }): ShotHandoff {
  const shot = m.items.find(i => i.id === segmentId && i.kind === 'segment');
  if (!shot) return { blocked: 'wizards.movie.shot.unknown' };
  const order = m.items.filter(i => i.kind === 'segment');
  if (shot.continuous && order[0]?.id !== shot.id) return { blocked: 'wizards.movie.shot.continued' };
  const ltx = sceneFamily(m, shot);
  // *Auto* lets each family pick its own canvas; a film of both needs one.
  if (m.aspect === 'auto' && !ltx !== !m.render?.family) return { blocked: 'wizards.movie.shot.ltxAspect' };
  if (ltx && track) return { blocked: 'wizards.movie.shot.ltxAudio' };
  const settings = shotSettings(shot, defaultModel, env, ltx, sceneLoras(m, shot));
  if ('blocked' in settings) return settings;
  const { model, loras } = settings;
  let batch: ReturnType<typeof boundBatch> | undefined;
  try { if (track && boundDirector(m, shot)) throw new Error('Cast-bound dialogue cannot use a song as a scene reference.'); if (boundDirector(m, shot)) batch = boundBatch(m, [shot], toSrc); }
  catch (error) { return { blocked: 'wizards.movie.shot.scriptError', detail: (error as Error).message }; }
  const parts = batch?.parts ?? (ltx ? ltxParts(shot, toSrc) : sceneParts([shot], toSrc, takeRefmods(m, [shot])));
  if ('blocked' in parts) return parts;
  const stray = !batch && !shot.scripted && strayRefmodTag(m, shot);
  if (stray) return { blocked: 'wizards.movie.shot.refmodTag', detail: stray };
  const refmods = batch?.effective[0].mods ?? takeRefmods(m, [shot]);
  if (!shot.scripted && refmods.length > MOVIE_LIMITS.refmods) return { blocked: 'wizards.movie.shot.refmodLimit' };
  const pictures = hasVisual(parts, refmods);
  const audio = track && (!songMode(m) || singsIn(m, shot)) ? shotAudio(m, shot, pictures, track, toSrc) : undefined;
  if (audio && 'blocked' in audio) return audio;
  let directorTakes: ReturnType<typeof structuredTakes>;
  try { directorTakes = batch
    ? [approvedBoundPrompt(shot, batch.drafts[0]!)]
    : structuredTakes(m, [shot], parts, !!track, [videoFrames('minimax-h3', shot.seconds ?? 0, 24) / 24]); }
  catch (error) { return { blocked: 'wizards.movie.shot.scriptError', detail: (error as Error).message }; }
  const pipeline = audio && parts.pipeline !== 'ref2v' ? 'ref2v' : parts.pipeline;
  const stem = movieFileStem(m, shot);
  return {
    skipped: 0,
    handoff: {
      ...(stem ? { movieNames: [stem] } : {}),
      wizard: 'movie', strategy: shot.id, pipeline, source: 'movie', model,
      ...(parts.frames ? { frames: parts.frames } : {}), ...(parts.videoRefs ? { videoRefs: parts.videoRefs } : {}), ...(parts.source ? { sourceVideo: parts.source } : {}), ...(ltx ? { mixed: true as const } : {}), ...(parts.sourceStrength !== undefined ? { sourceStrength: parts.sourceStrength } : {}),
      positive: directorTakes?.[0]?.prompt ?? withTriggers(shotPrompt(m, shot), sceneLoras(m, shot)), ...(directorTakes ? { directorTakes } : {}), ...movieCanvas(m), ...renderSampling(m, shot, ltx ?? SHOT_FAMILY, model.name, defaultModel.name), seconds: shot.seconds, ...(ltx ? { fps: 24 } : { dials: sceneDials(m, shot), refmods: directorTakes?.[0] ? refmods.filter(mod => directorTakes[0]!.refmods.some(row => row.name === mod.name)) : refmods }), run, ...(loras.length ? { loras } : {}), ...(audio ? audio : {}),
    },
  };
}
/** Records what a wizard run reported for a shot: a finished video becomes the item's result, any other end marks it failed. */
export function recordShotRun(m: MovieManifest, segmentId: string, run: { state: string; job?: { id: string }; picture?: { path: string; video?: boolean } }, seconds?: number, session?: string): MovieManifest {
  if (run.state === 'succeeded' && run.picture?.video) return completeItem(m, segmentId, { outputId: run.picture.path, ...(run.job ? { jobId: run.job.id } : {}), ...(seconds ? { seconds } : {}), ...(session ? { session } : {}) });
  return run.state === 'failed' || run.state === 'cancelled' || run.state === 'succeeded' ? failItem(m, segmentId) : m;
}
