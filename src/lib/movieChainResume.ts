/**
 * Movie Maker chains (UX-22d4b2): making a seamless chain again from its first changed scene instead of from the start. The node pack keeps
 * the checkpoint of every finished step in the chain's Continuity session; a kept scene is found there by the file its result names. A chain
 * goes on from a checkpoint only where the pack would accept it (same model family, same canvas) and every kept scene is an ancestor of it.
 * Anything else means the whole chain is made, as before. Pure: the session listings are passed in.
 */
import { chains, chainSession, type Chain } from './movieChains.ts';
import { movieSize, movieRender } from './movieRender.ts';
import { sceneFamily, type MovieItem, type MovieManifest } from './movieManifest.ts';
import { sceneParts, SHOT_FAMILY, takeRefmods } from './movieSegments.ts';
import type { ModeFamily } from './continuity.ts';
import type { H3Clip } from './jobs.ts';

/** Session listings by session id, as the backend gave them. A session that could not be read is an empty list. */
export type ChainClips = ReadonlyMap<string, readonly H3Clip[]>;
/** `from`: position in the chain of the first scene that is made; `kept`: the checkpoints of the scenes before it, in order. */
export interface ChainResume { from: number; session: string; kept: { clipId: string; modeFamily: ModeFamily }[] }

const shotsOf = (m: MovieManifest, chain: Chain) => chain.ids.map(id => m.items.find(i => i.id === id && i.kind === 'segment')).filter((s): s is MovieItem => !!s);
const resultOf = (s: MovieItem) => s.revisions.find(r => r.n === s.revision)?.result;
const isMade = (s: MovieItem) => s.state === 'done' && !s.remake;
/** Position of the first scene of a chain that has to be made (not made, outdated, failed or marked *Remake*); -1 when none has. */
export const chainStart = (m: MovieManifest, chain: Chain): number => shotsOf(m, chain).findIndex(s => !isMade(s));
/** The session the scene's checkpoint is in: recorded with its result; results from before 0.4.38 were made under the chain's place in the film. */
const sessionOf = (m: MovieManifest, s: MovieItem, index: number) => resultOf(s)?.session ?? chainSession(m.id, index);

/** The sessions to read before `chainResume` can answer for this movie: those of finished scenes that another scene continues. */
export function resumeSessions(m: MovieManifest): string[] {
  return [...new Set(chains(m).flatMap((c, index) => shotsOf(m, c).slice(0, -1).filter(s => isMade(s) && !!resultOf(s)).map(s => sessionOf(m, s, index))))];
}

/** Whether the output path a result recorded is the file this checkpoint was exported to. */
const isExport = (path: string, clip: H3Clip) => clip.export?.type === 'output'
  && `/${path.replace(/\\/g, '/')}`.endsWith(`/${[...clip.export.subfolder.split(/[\\/]+/).filter(Boolean), clip.export.filename].join('/')}`);

/** How the chain can go on at scene `from` (by default its first scene that has to be made); undefined = only from the start. */
export function chainResume(m: MovieManifest, chain: Chain, index: number, clips: ChainClips, from: number = chainStart(m, chain)): ChainResume | undefined {
  const shots = shotsOf(m, chain);
  if (from < 1 || from >= shots.length || shots.length !== chain.ids.length || !shots.slice(0, from).every(isMade) || shots.some(s => sceneFamily(m, s))) return undefined;
  const size = movieSize(m.aspect, movieRender(m).resolution, SHOT_FAMILY), parts = sceneParts(shots, p => p, takeRefmods(m, shots));
  if (!size || 'blocked' in parts) return undefined;
  const family: ModeFamily = parts.pipeline === 'ref2v' ? 'ref2va' : 'fl2va';
  const session = sessionOf(m, shots[from - 1], index), list = clips.get(session) ?? [];
  const kept: ChainResume['kept'] = [];
  // Backwards from the clip that is continued: each parent has to be the clip of the scene before.
  let clip = list.find(c => isExport(resultOf(shots[from - 1])?.outputId ?? '', c));
  for (let k = from - 1; k >= 0; k -= 1) {
    if (!clip || !isExport(resultOf(shots[k])?.outputId ?? '', clip) || clip.modeFamily !== family || clip.width !== size.width || clip.height !== size.height) return undefined;
    kept.unshift({ clipId: clip.clipId, modeFamily: family });
    const parent = clip.parent;
    if (k === 0) return parent ? undefined : { from, session, kept };
    clip = list.find(c => c.clipId === parent);
  }
  return undefined;
}
