/**
 * Movie Maker segment stage (UX-22d4a): turns one planned shot into an ordinary MiniMax H3 draft for Generate — text-to-video, or
 * REF2VA with the shot's cast pictures as references — and records the finished clip on the manifest. Only shots that start a new take
 * (a cut) are handled; continued shots need H3 Continuity and are reported as not supported yet. Nothing here runs anything.
 */
import { completeItem, failItem, sceneDials, sceneFamily, songMode, MOVIE_LIMITS, type MovieItem, type MovieManifest, type SceneRefMod } from './movieManifest.ts';
import { actualSeconds } from './movieStory.ts';
import { singsIn, sungIn } from './movieSong.ts';
import type { WizardHandoff, WizardPicture } from './wizards.ts';
import { renderCanvas, renderSampling } from './movieRender.ts';

/** The video family every Movie Maker shot is made with. */
export const SHOT_FAMILY = 'minimax-h3';

export const H3_REFERENCE_LIMIT = 12;
const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;

/** How a scene's inputs go to Generate: its frames (I2VA/FL2VA) or its references (REF2VA) with every Director option, as Generate holds them. */
export interface SceneHandoffParts { pipeline: 't2v' | 'i2v' | 'v2v' | 'ref2v'; frames?: NonNullable<WizardHandoff['frames']>; videoRefs?: NonNullable<WizardHandoff['videoRefs']>; source?: WizardPicture }
/** Pipeline and inputs from the scenes' inputs (a chain passes all its scenes: frames come from the first, references from all, without repeats). */
export function sceneParts(scenes: MovieItem[], toSrc: (path: string) => string, refmods: readonly SceneRefMod[] = []): SceneHandoffParts | { blocked: string } {
  const pic = (x: { path: string }): WizardPicture => ({ name: fileName(x.path), path: x.path, src: toSrc(x.path) });
  const first = scenes[0]?.inputs;
  const refs = scenes.flatMap(s => s.inputs?.refs ?? []).filter((r, n, all) => all.findIndex(x => x.path === r.path && x.mediaMode === r.mediaMode) === n);
  const frames = first?.first || first?.last ? { ...(first.first ? { first: pic(first.first) } : {}), ...(first.last ? { last: pic(first.last) } : {}) } : undefined;
  // MiniMax H3 does not mix frames with references (`family.video.mixReferences`); the scene editor keeps them apart, a chain could join them.
  if ((refs.length || refmods.length) && frames) return { blocked: 'wizards.movie.shot.mixedInputs' };
  if (refs.length > H3_REFERENCE_LIMIT) return { blocked: 'wizards.movie.shot.tooManyRefs' };
  if (refs.length || refmods.length) return { pipeline: 'ref2v', ...(refs.length ? { videoRefs: refs.map(r => ({ ...r, name: fileName(r.path), src: toSrc(r.path) })) } : {}) };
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
  return all.filter((r, n) => all.findIndex(x => x.name === r.name) === n).slice(0, MOVIE_LIMITS.refmods);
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
/** What Generate has installed, so a shot's own model and LoRAs can be checked before anything is handed over. */
export interface ShotEnv { resolveModel: (name: string) => { name: string; path: string; /** Absent = MiniMax H3. */ family?: string } | undefined; hasLora: (name: string, family?: string) => boolean }
export type ShotBlock = { blocked: 'wizards.movie.shot.modelMissing' | 'wizards.movie.shot.loraMissing'; detail: string };
/** The model and LoRAs a shot is made with: its own model when set (it must be installed), else the default; its LoRAs must all be installed. */
export function shotSettings(shot: MovieItem, defaultModel: { name: string; path: string }, env?: ShotEnv, family: string | undefined = shot.family): { model: { name: string; path: string }; loras: { name: string; strength: number }[] } | ShotBlock {
  let model = defaultModel;
  if (shot.model) {
    const own = env?.resolveModel(shot.model);
    if (env && (!own || (own.family ?? SHOT_FAMILY) !== (shot.family ?? SHOT_FAMILY))) return { blocked: 'wizards.movie.shot.modelMissing', detail: shot.model };
    if (own) model = { name: own.name, path: own.path };
  }
  const loras = (shot.loras ?? []).map(l => ({ name: l.name, strength: l.strength }));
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
  return { audioRef: { name: track.path.split(/[\\/]/).pop() ?? track.path, path: track.path, src: toSrc(track.path), trimStart: start, trimEnd: to } };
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
/** What a singing scene of a music video says about the song, in the words that made H3 sing it in sync. */
export function songLine(m: MovieManifest, shot: MovieItem): string {
  if (!singsIn(m, shot)) return '';
  const tag = songTag(shot), words = sungIn(m, shot.id);
  return `${tag} is the voice source for the singer, lending its vocal timbre, singing style, melody and lyrics. The singer sings on camera with it from beginning to end, the lips in sync with every word${words ? `: <d>${words}</d>` : ''}.`;
}
/** Text of the scene as the model reads it: what happens and who is in it, the state it starts from and ends in, and the spoken lines. */
export function shotPrompt(m: MovieManifest, shot: MovieItem, take: readonly MovieItem[] = [shot]): string {
  // A Prompt Forge prompt is finished: its states and lines are already written into it.
  if (shot.forged) return withRefmodTags(m, shot, shot.text.trim(), take);
  const parts = [shot.text.trim()];
  if (shot.entry?.trim()) parts.push(`At the start: ${shot.entry.trim()}`);
  for (const d of shot.dialogue ?? []) parts.push(`${d.speaker} says: "${d.line}"${d.delivery ? ` (${d.delivery})` : ''}.`);
  if (shot.exit?.trim()) parts.push(`At the end: ${shot.exit.trim()}`);
  const song = songLine(m, shot);
  if (song) parts.push(song);
  return withRefmodTags(m, shot, parts.filter(Boolean).join(' '), take);
}
/**
 * The hand-over for one scene. `blocked` is an i18n key. The scene's frames, source clip and references go to Generate exactly as the
 * scene editor assigned them; with none the scene is plain text-to-video. `toSrc` makes a webview URL for a path.
 */
export function shotHandoff(m: MovieManifest, segmentId: string, defaultModel: { name: string; path: string }, run: boolean, toSrc: (path: string) => string, env?: ShotEnv, track?: { path: string; seconds: number }): ShotHandoff {
  const shot = m.items.find(i => i.id === segmentId && i.kind === 'segment');
  if (!shot) return { blocked: 'wizards.movie.shot.unknown' };
  const order = m.items.filter(i => i.kind === 'segment');
  if (shot.continuous && order[0]?.id !== shot.id) return { blocked: 'wizards.movie.shot.continued' };
  const ltx = sceneFamily(m, shot);
  // *Auto* lets each family pick its own canvas; a film of both needs one.
  if (m.aspect === 'auto' && !ltx !== !m.render?.family) return { blocked: 'wizards.movie.shot.ltxAspect' };
  if (ltx && track) return { blocked: 'wizards.movie.shot.ltxAudio' };
  const settings = shotSettings(shot, defaultModel, env, ltx);
  if ('blocked' in settings) return settings;
  const { model, loras } = settings;
  const parts: ReturnType<typeof ltxParts> = ltx ? ltxParts(shot, toSrc) : sceneParts([shot], toSrc, takeRefmods(m, [shot]));
  if ('blocked' in parts) return parts;
  const stray = strayRefmodTag(m, shot);
  if (stray) return { blocked: 'wizards.movie.shot.refmodTag', detail: stray };
  const refmods = takeRefmods(m, [shot]), pictures = hasVisual(parts, refmods);
  const audio = track && (!songMode(m) || singsIn(m, shot)) ? shotAudio(m, shot, pictures, track, toSrc) : undefined;
  if (audio && 'blocked' in audio) return audio;
  const pipeline = audio && parts.pipeline !== 'ref2v' ? 'ref2v' : parts.pipeline;
  return {
    skipped: 0,
    handoff: {
      wizard: 'movie', strategy: shot.id, pipeline, source: 'movie', model,
      ...(parts.frames ? { frames: parts.frames } : {}), ...(parts.videoRefs ? { videoRefs: parts.videoRefs } : {}), ...(parts.source ? { sourceVideo: parts.source } : {}), ...(ltx ? { mixed: true as const } : {}), ...(parts.sourceStrength !== undefined ? { sourceStrength: parts.sourceStrength } : {}),
      positive: shotPrompt(m, shot), ...movieCanvas(m), ...renderSampling(m, shot, ltx ?? SHOT_FAMILY, model.name, defaultModel.name), seconds: shot.seconds, ...(ltx ? { fps: 24 } : { dials: sceneDials(m, shot), refmods }), run, ...(loras.length ? { loras } : {}), ...(audio ? audio : {}),
    },
  };
}
/** Records what a wizard run reported for a shot: a finished video becomes the item's result, any other end marks it failed. */
export function recordShotRun(m: MovieManifest, segmentId: string, run: { state: string; job?: { id: string }; picture?: { path: string; video?: boolean } }, seconds?: number): MovieManifest {
  if (run.state === 'succeeded' && run.picture?.video) return completeItem(m, segmentId, { outputId: run.picture.path, ...(run.job ? { jobId: run.job.id } : {}), ...(seconds ? { seconds } : {}) });
  return run.state === 'failed' || run.state === 'cancelled' || run.state === 'succeeded' ? failItem(m, segmentId) : m;
}
