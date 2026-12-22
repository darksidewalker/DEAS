/**
 * Movie Maker scene prompts through Prompt Forge (UX-22d7c): the planner decides the story, the scenes and which media go where; the
 * prompt each scene is generated with is then written by the scene model's own Prompt Forge writer — for MiniMax H3 the Director
 * (`/dasiwa/h3/forge`) with the scene's real mode (REF2VA / I2VA / FL2VA / L2VA / T2VA), its references with their labels, people and
 * "what to take", its length, the movie canvas and Cast cards from the media notes — exactly the request the Prompt Forge tab and the
 * hammer send for a Generate run. Other scene families get their writer here as they are added (`sceneWriter`).
 */
import families from '../families/builtin.json' with { type: 'json' };
import { dialectOf, forgeH3, forgePicture, H3, labelCharacters, type H3Request } from './forge';
import type { MediaItem } from './media';
import type { MovieItem, MovieManifest, SceneMedia, SceneRef } from './movieManifest';
import { forgeLabels, h3ForgeContext, type VideoRef } from '../features/studio/ReferencesPanel';

/** The writer a scene family's prompts come from (`null`: none yet; the planner's text is used). */
export const sceneWriter = (family: string): 'h3' | null => dialectOf(family) === H3 ? 'h3' : null;

export interface SceneForgeSettings {
  /** Prompt Forge model id (the Forge tab's own list) and the Director's Detail / Creativity preset / Shots / See pictures. */
  model: string; detail: number; creativity: string; shots: string | number; seePictures: boolean;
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
  return parts.filter(Boolean).join('\n');
}

/**
 * The Director request for one scene, or why there is none. Pictures outside Generate's input/output folders are uploaded
 * into the backend's input folder when the request is sent (`forgeH3`), as Run does.
 */
export function sceneForgeRequest(m: MovieManifest, sceneId: string, s: SceneForgeSettings): { request: H3Request } | { blocked: 'noScene' | 'noText' | 'noWriter' } {
  const scene = m.items.find(i => i.id === sceneId && i.kind === 'segment');
  if (!scene) return { blocked: 'noScene' };
  const family = scene.family ?? 'minimax-h3';
  if (sceneWriter(family) !== 'h3') return { blocked: 'noWriter' };
  const brief = sceneBrief(m, scene);
  if (!scene.text.trim()) return { blocked: 'noText' };
  const v = scene.inputs ?? {};
  const refs = (v.refs ?? []).map(r => asRef(r, s.toSrc));
  const pipeline = v.source ? 'v2v' : refs.length ? 'ref2v' : v.first || v.last ? 'i2v' : 't2v';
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

/** Writes one scene's prompt with the Director; `request_id` lets Stop cancel it. */
export const forgeScene = (endpoint: string, root: string, request: H3Request, requestId: string) => forgeH3(endpoint, root, { ...request, request_id: requestId });
