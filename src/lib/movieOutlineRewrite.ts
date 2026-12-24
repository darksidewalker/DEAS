/**
 * Which written scenes of a stopped stepped plan have to be written again after the outline (or the movie) changed. It is read from the
 * scene request itself: each written scene keeps a fingerprint of the request it was written from, and it is stale when the request it
 * would be sent now differs. So the set follows `sceneRequest` (story so far, previous scene as written, next beats, transitions, what
 * the context window leaves out) instead of a second description of it. A change of the story bible, visual style, cast, title or
 * aspect makes every written scene stale, also where the window had left a part of it out. Pure; nothing is stored but hashes.
 */
import { sceneRequest, type SceneContext, type WrittenScene } from './moviePlanSteps.ts';

export interface SceneBasis {
  /** The context window the scene was written with: choosing another one later makes nothing stale. */
  context: number;
  /** The scene's number (0-based) and how many scenes there were (missing in a plan from before 0.4.32: `placedBasis`). */
  index?: number; total?: number;
  film: string; own: string; media: string;
  /** The previous scene's text and end as the request held them; null when it was written without them (it failed, or was not written). */
  previous: string | null;
  request: string;
}
/** Why a scene is written again, the first that applies: the film's own data, its own outline entry, its number in the film, its media or video model, the previous scene's text, or what it is told about other scenes. */
export type RewriteWhy = 'film' | 'own' | 'place' | 'media' | 'neighbour' | 'previous';
export const REWRITE_REASONS: readonly RewriteWhy[] = ['film', 'own', 'place', 'media', 'neighbour', 'previous'];

/** 53-bit string hash (cyrb53): only tells a changed request from the same one. */
export function fingerprint(s: string): string {
  let a = 0xdeadbeef, b = 0x41c6ce57;
  for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); a = Math.imul(a ^ c, 2654435761); b = Math.imul(b ^ c, 1597334677); }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return (4294967296 * (2097151 & b) + (a >>> 0)).toString(36);
}
/**
 * The request as scenes are written in order: without the next scene's written text (it only exists on a retry or a review rewrite and
 * the scene does not follow from it) and without a reviewer's finding.
 */
function canonical(c: SceneContext, withPrevious: boolean): SceneContext {
  const { fix: _fix, previous, next, ...rest } = c;
  return {
    ...rest,
    ...(previous ? { previous: withPrevious ? previous : { title: previous.title, beat: previous.beat, transition: previous.transition } } : {}),
    ...(next ? { next: { title: next.title, beat: next.beat, transition: next.transition } } : {}),
  };
}
const ownPrint = (c: SceneContext, index: number, total: number) => fingerprint(JSON.stringify([c.scene.title, c.scene.beat, c.scene.seconds, c.scene.transition, index, total]));
/** A basis from before scene numbers were kept, for scene `index` of the outline it was written in. */
export const placedBasis = (b: SceneBasis, index: number, total: number): SceneBasis => b.total === undefined ? { ...b, index, total } : b;
/** The fingerprint of a scene written from `c`. */
export function sceneBasis(c: SceneContext, context: number, withPrevious = true): SceneBasis {
  const used = canonical(c, withPrevious), r = sceneRequest(used, context), s = used.scene, p = used.previous;
  return {
    context, index: used.index, total: used.total,
    film: fingerprint(JSON.stringify([used.title, used.aspect, used.lore, used.style ?? '', used.cast])),
    own: ownPrint(used, used.index, used.total),
    media: fingerprint(JSON.stringify([s.inputs, !!s.ltx])),
    previous: p?.text || p?.exit ? fingerprint(JSON.stringify([p.text ?? '', p.exit ?? ''])) : null,
    request: fingerprint(`${r.system}\n${r.user}`),
  };
}
/**
 * The written scenes (0-based) that are stale, with why. `contextOf(n)` is scene `n`'s context now, with the written texts. With
 * `follow`, a scene written from the text of a stale one is stale too (that text is going to be replaced): the set to show before
 * continuing. Without it, only what differs right now: what the writing loop asks for scene by scene, after the ones before it. How many
 * scenes there are in all (the "of 9" of a request) makes nothing stale: only a scene's own number and what it is told do.
 */
export function staleScenes(written: readonly (WrittenScene | null)[], basis: readonly (SceneBasis | null)[], contextOf: (n: number) => SceneContext, follow: boolean): Map<number, RewriteWhy> {
  const out = new Map<number, RewriteWhy>();
  written.forEach((w, n) => {
    const b = basis[n];
    if (!w || !b) return;
    const context = contextOf(n), c = { ...context, total: b.total ?? context.total };
    const now = sceneBasis(c, b.context, b.previous !== null);
    const why: RewriteWhy | undefined = now.film !== b.film ? 'film'
      : now.request === b.request ? (follow && b.previous !== null && out.has(n - 1) ? 'previous' : undefined)
      : now.own !== b.own ? (ownPrint(c, b.index ?? c.index, c.total) === b.own ? 'place' : 'own') : now.media !== b.media ? 'media' : now.previous !== b.previous ? 'previous' : 'neighbour';
    if (why) out.set(n, why);
  });
  return out;
}
