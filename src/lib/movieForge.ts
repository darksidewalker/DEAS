/**
 * Movie Maker scene prompts through Prompt Forge (UX-22d7c): the planner decides the story, the scenes and which media go where; the
 * prompt each scene is generated with is then written by the scene model's own Prompt Forge writer — for MiniMax H3 the Director
 * (`/dasiwa/h3/forge`) with the scene's real mode (REF2VA / I2VA / FL2VA / L2VA / T2VA), its references with their labels, people and
 * "what to take", its length, the movie canvas and Cast cards from the media notes — exactly the request the Prompt Forge tab and the
 * hammer send for a Generate run. An LTX scene is written by the node pack's LTX writer (`/dasiwa/llm/write`), the one Generate's
 * hammer uses for LTX. Other scene families get their writer here as they are added (`sceneWriter`).
 */
import families from '../families/builtin.json' with { type: 'json' };
import { dialectOf, forgeH3, forgePicture, H3, labelCharacters, stageReferences, writePrompt, type H3Reference, type H3Request, type H3Result, type WriteRequest } from './forge';
import type { MediaItem } from './media';
import { isSceneFamily, sceneFamily, type MovieItem, type MovieManifest, type SceneMedia, type SceneRef } from './movieManifest';
import { singsIn, songSpan, sungIn, sungLines } from './movieSong';
import { songMode } from './movieManifest';
import { fingerprint } from './movieOutlineRewrite';
import { songTag, takeRefmods } from './movieSegments';
import { forgeLabels, forgeReferences, h3ForgeContext, type VideoRef } from '../features/studio/ReferencesPanel';

/** The writer a scene family's prompts come from (`null`: none yet; the planner's text is used). */
export const sceneWriter = (family: string): 'h3' | 'ltx' | null => dialectOf(family) === H3 ? 'h3' : isSceneFamily(family) ? 'ltx' : null;

export interface SceneForgeSettings {
  /** Prompt Forge model id (the Forge tab's own list) and the Director's Detail / Creativity preset / Shots / See pictures. */
  model: string; detail: number; creativity: string; /** Creativity as its 1–10 step (the LTX writer takes the number). */ creativityStep?: number; shots: string | number; seePictures: boolean;
  /** The canvas every shot is made at (the movie's resolution on its aspect; the model's default for *Auto*). */
  canvas: { width: number; height: number };
  inputRoot?: string; outputRoot?: string;
  toSrc: (path: string) => string;
}
const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const item = (x: SceneMedia, toSrc: (p: string) => string): MediaItem => ({ name: fileName(x.path), path: x.path, src: toSrc(x.path), media: x.media });
const asRef = (r: SceneRef, toSrc: (p: string) => string): VideoRef => ({
  item: item(r, toSrc), second: r.second, strength: r.strength, mediaMode: r.mediaMode,
  ...(r.trimStart !== undefined ? { trimStart: r.trimStart } : {}), ...(r.trimEnd !== undefined ? { trimEnd: r.trimEnd } : {}), ...(r.sourceDuration !== undefined ? { sourceDuration: r.sourceDuration } : {}),
  ...(r.videoRole ? { videoRole: r.videoRole } : {}),
  ...(r.label ? { label: r.label } : {}), ...(r.instructions ? { instructions: r.instructions } : {}), ...(r.who ? { who: r.who } : {}), ...(r.whoAxis ? { whoAxis: r.whoAxis } : {}),
  ...(r.boxes ? { boxes: r.boxes } : {}), ...(r.keep ? { keep: r.keep } : {}), ...(r.drop ? { drop: r.drop } : {}), ...(r.description ? { description: r.description } : {}),
});

/** A scene as it was before Prompt Forge wrote its prompt. */
const beforeForge = (scene: MovieItem): MovieItem => scene.draft === undefined ? scene : { ...scene, text: scene.draft, forged: undefined };
/** A text that is a finished MiniMax H3 prompt already, whoever wrote it. */
export const isH3Prompt = (text: string): boolean => /^[ \t]*(subject_definitions|detailed_description|integrated_multimodal_description):/m.test(text);
/** Everything the Director is told about a scene, as a fingerprint: another length, medium, neighbour or sung word gives another one. */
export function forgePrint(m: MovieManifest, sceneId: string): string | undefined {
  const r = sceneForgeRequest(m, sceneId, { model: '', detail: 0, creativity: '', shots: '', seePictures: false, canvas: { width: 0, height: 0 }, toSrc: p => p });
  if ('blocked' in r) return undefined;
  const { mode, brief, references, cast } = r.request;
  return fingerprint(JSON.stringify([mode, brief, Math.round((r.request.duration ?? 0) * 100), references, cast ?? null]));
}
/** Whether a MiniMax H3 scene still has to go through Prompt Forge before it is made: never written, or written from something that changed. */
export function needsForge(m: MovieManifest, sceneId: string): boolean {
  const scene = m.items.find(i => i.id === sceneId && i.kind === 'segment');
  if (!scene || scene.locked || sceneFamily(m, scene) || !scene.text.trim()) return false;
  if (scene.forged) return scene.draft !== undefined && forgePrint(m, sceneId) !== scene.forgedFrom;
  return !isH3Prompt(scene.text);
}
/** What a prompt from the Forge changes on its scene. */
export function forgedPatch(m: MovieManifest, sceneId: string, prompt: string): Pick<MovieItem, 'text' | 'forged' | 'draft' | 'forgedFrom'> {
  const scene = m.items.find(i => i.id === sceneId), print = scene && !sceneFamily(m, scene) ? forgePrint(m, sceneId) : undefined;
  return { text: prompt, forged: true, ...(scene && print ? { draft: beforeForge(scene).text, forgedFrom: print } : { draft: undefined, forgedFrom: undefined }) };
}
/** What the writer is told about the song in a scene of a music video. */
function songBrief(m: MovieManifest, scene: MovieItem): string {
  const words = sungIn(m, scene.id);
  if (!singsIn(m, scene)) return `This is a scene of a music video in which nobody sings or speaks${words ? `; what is seen follows the words heard over it: "${words}"` : '; what is seen follows the music'}.`;
  const tag = songTag(scene);
  const span = songSpan(m, scene.id), length = span ? Math.round((span.to - span.from) * 10) / 10 : scene.seconds ?? 0, lines = sungLines(m, scene.id);
  // `fully_copy` is H3's word for a track that is the clip's own soundtrack; with `reference` it only borrows from it and sings at other times.
  return [
    `This is a scene of a music video. ${tag} is the song itself: exactly the ${length} s that play in this clip, from its first frame to its last. It is reused, not imitated: the summary's task type includes \`audio reuse\`, and its line in retention_analysis is \`${tag}: fully_copy\`, the whole track is the clip's whole final soundtrack, at the same times.`,
    `${tag} is also the voice of the singer (S1), who sings it on camera, the face towards the camera and the mouth clearly visible in every shot. The lips form every word at the moment it is heard in ${tag}, and rest where nobody sings.`,
    ...(lines.length ? [`What is sung when, in seconds of this clip; the words go inside <d></d>, unchanged and in this order, with these times: ${lines.map(l => `${l.from.toFixed(1)}-${l.to.toFixed(1)} "${l.text.replace(/["“”„]/g, '')}"`).join('; ')}. What is seen fits these words.`] : []),
    `Movements and cuts follow the beat of ${tag}. Nothing else is heard: overall_soundscape says that ${tag} is the only sound of the clip, without ambience, steps or effects, and non_diegetic_music is N/A.`,
  ].join(' ');
}
/**
 * The brief the Director writes the scene from: what happens (the planner's or your scene text), how it joins the previous scene, the
 * state it starts from and ends in, and the spoken lines. Pictures are not described here — the Director reads them as references.
 */
export function sceneBrief(m: MovieManifest, scene: MovieItem): string {
  const scenes = m.items.filter(i => i.kind === 'segment'), at = scenes.findIndex(i => i.id === scene.id), prev = at > 0 ? scenes[at - 1] : undefined;
  const parts = [scene.text.trim()];
  if (prev && scene.continuous) parts.push(`This shot continues the previous shot seamlessly, in the same take${prev.exit?.trim() ? `, from: ${prev.exit.trim()}` : ''}.`);
  if (scene.entry?.trim()) parts.push(`At the start: ${scene.entry.trim()}`);
  for (const d of scene.dialogue ?? []) parts.push(`${d.speaker} says: "${d.line}"${d.delivery ? ` (${d.delivery})` : ''}.`);
  if (scene.exit?.trim()) parts.push(`At the end: ${scene.exit.trim()}`);
  takeRefmods(m, [scene]).forEach((r, n) => parts.push(`<RefMod ${n + 1}> is a further reference${r.kinds?.length ? ` (${r.kinds.join(' and ')})` : ''} that is given to the video model besides the listed ones${r.description.trim() ? `: ${r.description.trim()}` : ''}. ${r.kinds?.length && !r.kinds.includes('image') ? 'Give it its own line in subject_definitions and retention_analysis' : 'It shows what a subject looks like: cite it inside that subject\'s definition ("<Subject 1> is ..., whose look comes from <RefMod ' + (n + 1) + '>"), and say in retention_analysis that this look is kept in every shot'}. Name it by exactly this tag, never by another number.`));
  if (songMode(m)) parts.push(songBrief(m, scene));
  return parts.filter(Boolean).join('\n');
}

/**
 * The Director request for one scene, or why there is none. Pictures outside Generate's input/output folders are uploaded
 * into the backend's input folder when the request is sent (`forgeH3`), as Run does.
 */
export function sceneForgeRequest(m: MovieManifest, sceneId: string, s: SceneForgeSettings): { request: H3Request } | { blocked: 'noScene' | 'noText' | 'noWriter' } {
  const own = m.items.find(i => i.id === sceneId && i.kind === 'segment');
  if (!own) return { blocked: 'noScene' };
  // Written again, a prompt starts from the scene's own text, not from the last prompt.
  const scene = beforeForge(own), family = sceneFamily(m, scene) ?? 'minimax-h3';
  if (sceneWriter(family) !== 'h3') return { blocked: 'noWriter' };
  let brief = sceneBrief(m, scene);
  if (!scene.text.trim()) return { blocked: 'noText' };
  const v = scene.inputs ?? {};
  const refs = (v.refs ?? []).map(r => asRef(r, s.toSrc));
  // The scene's part of the song goes with the references, as it will when the scene is made.
  const mods = takeRefmods(m, [scene]).length, span = (refs.length || mods) && singsIn(m, scene) ? songSpan(m, scene.id) : undefined;
  if (span) refs.push({ item: item({ path: m.items.find(i => i.kind === 'music')!.file!, media: 'audio' }, s.toSrc), second: 0, strength: 1, mediaMode: 'audio', trimStart: span.from, trimEnd: span.to, instructions: 'the song itself, copied whole as the soundtrack of the clip (fully_copy); the singer\'s voice' });
  const pipeline = v.source ? 'v2v' : refs.length || mods ? 'ref2v' : v.first || v.last ? 'i2v' : 't2v';
  const ctx = h3ForgeContext({
    pipeline, media: v.source ? item(v.source, s.toSrc) : v.first ? item(v.first, s.toSrc) : null, lastFrame: v.last ? item(v.last, s.toSrc) : null,
    refs, sourceAudio: false, seconds: scene.seconds ?? 5, canvas: s.canvas, inputRoot: s.inputRoot, outputRoot: s.outputRoot,
  });
  // Cast cards: a reference holding one character gets that medium's note as the character's look (the Director keeps it consistent).
  const notes = new Map((m.media ?? []).map(x => [x.path, x.note?.trim() ?? '']));
  const labels = forgeLabels(refs);
  const cast: Record<string, string> = {};
  if (ctx.mode === 'REF2VA' && ctx.easy) refs.forEach((r, i) => {
    const who = r.boxes?.length ? r.boxes.map(b => b.n) : r.who ?? labelCharacters(labels[i]).map(Number);
    const note = notes.get(r.item.path ?? '');
    if (who.length === 1 && note) cast[String(who[0])] = note.slice(0, 600);
    else if (labels[i] === 'place' || labels[i] === 'style') { if (note) cast[labels[i]] = note.slice(0, 600); }
  });
  // With a sound among the references the Director takes no Cast cards: the notes go into the brief.
  if (span) refs.forEach((r, i) => { const note = notes.get(r.item.path ?? ''); if (note && r.item.media === 'image') brief += `\n${labels[i].replace(/-/g, ' ')}: ${note.slice(0, 600)}`; });
  const pictures = ctx.references.some(r => r.kind === 'image' && forgePicture(r));
  return {
    request: {
      model: s.model, mode: ctx.mode, brief, duration: ctx.duration, shots: s.shots, detail: s.detail, creativity: s.creativity,
      references: ctx.references, easy: ctx.easy, see_pictures: ctx.mode === 'REF2VA' && ctx.easy && pictures && s.seePictures,
      // No output_canvas: H3 prompts carry no aspect ratio or resolution, the shot's render settings set them.
      ...(Object.keys(cast).length ? { cast } : {}),
    },
  };
}

/** The canvas the Director is told about: the movie's exact canvas, else the scene family's default size. */
export function forgeCanvas(fixed: { width: number; height: number } | undefined, family = 'minimax-h3'): { width: number; height: number } {
  if (fixed) return fixed;
  const d = (families as { id: string; defaults?: { width?: number; height?: number } }[]).find(f => f.id === family)?.defaults;
  return { width: d?.width ?? 1024, height: d?.height ?? 768 };
}

/** The pictures of an LTX scene in the order they appear, with what their notes say they show. */
function ltxPictures(m: MovieManifest, scene: MovieItem): { path: string; media: 'image'; line: string; start: boolean }[] {
  const v = scene.inputs ?? {}, notes = new Map((m.media ?? []).map(x => [x.path, x.note?.trim() ?? '']));
  const shows = (path: string) => { const note = notes.get(path); return note ? `: ${note.slice(0, 600)}` : '.'; };
  const pic = (x: SceneMedia, line: string, start = false) => ({ path: x.path, media: 'image' as const, line: line + shows(x.path), start });
  return [
    ...(v.first ? [pic(v.first, 'It opens on a given picture', true)] : []),
    ...[...(v.refs ?? [])].sort((a, b) => a.second - b.second).map(r => pic(r, r.second > 0 ? `About ${r.second} s in, it reaches a given picture` : 'It opens on a given picture', r.second === 0)),
    ...(v.last ? [pic(v.last, 'It ends on a given picture')] : []),
  ];
}
/**
 * The LTX writer's request for one scene. Its guide reads the first attached picture as the opening one, so pictures are attached only
 * when the scene opens on one (and *See pictures* is on); otherwise they are described from their notes.
 */
export function ltxForgeRequest(m: MovieManifest, sceneId: string, s: SceneForgeSettings): { request: Omit<WriteRequest, 'images'>; pictures: H3Reference[] } | { blocked: 'noScene' | 'noText' | 'noWriter' } {
  const scene = m.items.find(i => i.id === sceneId && i.kind === 'segment');
  if (!scene) return { blocked: 'noScene' };
  const family = sceneFamily(m, scene), dialect = dialectOf(family);
  if (!family || !dialect) return { blocked: 'noWriter' };
  if (!scene.text.trim()) return { blocked: 'noText' };
  const list = ltxPictures(m, scene);
  const idea = [sceneBrief(m, scene), ...list.map(x => x.line), ...(scene.inputs?.source ? ['It follows the movement of a given source clip.'] : []), `It lasts ${scene.seconds ?? 5} seconds.`].join('\n');
  const pictures = s.seePictures && list[0]?.start ? forgeReferences(list.slice(0, 8).map(x => ({ item: item(x, s.toSrc), second: 0, strength: 1, mediaMode: 'video' as const })), 'I2VA', s.inputRoot, s.outputRoot).filter(forgePicture) : [];
  return { request: { model: s.model, write_for: dialect, idea: idea.slice(0, 16000), detail: s.detail, creativity: s.creativityStep ?? 5 }, pictures };
}

/** A scene's Prompt Forge write, whichever writer its model has; `run` does the call. */
export function sceneForgeJob(m: MovieManifest, sceneId: string, s: SceneForgeSettings): { run: (endpoint: string, root: string, requestId: string) => Promise<H3Result> } | { blocked: 'noScene' | 'noText' | 'noWriter' } {
  const scene = m.items.find(i => i.id === sceneId);
  if (!scene || !sceneFamily(m, scene)) {
    const r = sceneForgeRequest(m, sceneId, s);
    return 'blocked' in r ? r : { run: (endpoint, root, id) => forgeScene(endpoint, root, r.request, id) };
  }
  const r = ltxForgeRequest(m, sceneId, s);
  if ('blocked' in r) return r;
  return { run: async (endpoint, root) => {
    const images = (await stageReferences(endpoint, r.pictures)).flatMap(x => x.path ? [x.path] : []);
    const out = await writePrompt(endpoint, root, { ...r.request, images });
    return { simple_prompt: out.prompt, warnings: images.length && !out.saw_images ? ['The model cannot read pictures; the prompt was written from the text only.'] : [] };
  } };
}

/**
 * Writes one scene's prompt with the Director; `request_id` lets Stop cancel it. An answer the Forge itself throws away (small models lose the
 * thread now and then) is asked for once more.
 */
export async function forgeScene(endpoint: string, root: string, request: H3Request, requestId: string): Promise<H3Result> {
  const ask = () => forgeH3(endpoint, root, { ...request, request_id: requestId });
  try { return await ask(); } catch (e) { if (!/lost the thread|runaway|bad_prompt|Regenerate/i.test(String(e instanceof Error ? e.message : e))) throw e; return ask(); }
}
