/**
 * Movie Maker chains (UX-22d4b1): the hand-over of a chain of continued shots. Generate holds the chain's continuity plan apart from the
 * user's own, runs it with its own Run all (first take, then each shot continues the clip before it) and reports each shot's clip back.
 * This builds the hand-over only; nothing runs here.
 */
import { movieFileStem } from './movieManifest.ts';
import { chainPlan, chains, chainSession, type Chain } from './movieChains.ts';
import { approvedBoundPrompt, boundBatch, withTriggers, SHOT_FAMILY, movieCanvas, sceneParts, shotPrompt, shotSettings, strayRefmodTag, structuredTakes, takeRefmods, type ShotEnv } from './movieSegments.ts';
import { boundDirector } from './movieDirector.ts';
import { renderSampling } from './movieRender.ts';
import { sceneDials, sceneFamily, sceneLoras, MOVIE_LIMITS, type MovieManifest } from './movieManifest.ts';
import type { ChainResume } from './movieChainResume.ts';
import type { WizardHandoff } from './wizards.ts';

export type ChainHandoff = { handoff: Omit<WizardHandoff, 'n'>; skipped: number; actualSeconds: number[] } | { blocked: string; detail?: string };
/** The chain a shot belongs to, with its position among the movie's chains. */
export function chainOf(m: MovieManifest, shotId: string): { chain: Chain; index: number } | undefined {
  const all = chains(m), index = all.findIndex(c => c.ids.includes(shotId));
  return index < 0 ? undefined : { chain: all[index], index };
}
/**
 * The hand-over for a whole chain. The references of every scene in the chain are the REF2VA references of all its steps (the plan keeps
 * them for the continuations), so a person who only appears in a later scene is still available; the first scene's frames start the take.
 * With `resume` the scenes before `resume.from` keep their clips: their steps are pinned to them, so Generate goes on with the next one.
 * `blocked` is an i18n key; `detail` carries the first refusal of the family rules for display.
 */
export function chainHandoff(m: MovieManifest, chain: Chain, index: number, defaultModel: { name: string; path: string }, run: boolean, toSrc: (path: string) => string, env?: ShotEnv, referenceMode = false, resume?: ChainResume): ChainHandoff {
  if (referenceMode && chain.ids.length > 1) return { blocked: 'wizards.movie.shot.audioNoChain' };
  const shots = chain.ids.map(id => m.items.find(i => i.id === id && i.kind === 'segment')!);
  if (shots.some(s => !s)) return { blocked: 'wizards.movie.shot.unknown' };
  if (chain.ids.length > 1 && shots.some(s => sceneFamily(m, s))) return { blocked: 'wizards.movie.shot.ltxSeamless' };
  if (m.aspect === 'auto' && m.render?.family) return { blocked: 'wizards.movie.shot.ltxAspect' };
  // The continuity plan carries one model and one LoRA set for the whole chain: the first shot's (continued shots inherit them).
  const settings = shotSettings(shots[0], defaultModel, env, shots[0].family, sceneLoras(m, shots[0]));
  if ('blocked' in settings) return settings;
  const { model, loras } = settings;
  const planned = chainPlan(m, chain, chainSession(m.id, index));
  if (planned.problems.length) return { blocked: 'wizards.movie.shot.chainProblem', detail: planned.problems[0] };
  let batch: ReturnType<typeof boundBatch> | undefined;
  try { if (shots.some(shot => boundDirector(m, shot))) batch = boundBatch(m, shots, toSrc); }
  catch (error) { return { blocked: 'wizards.movie.shot.scriptError', detail: (error as Error).message }; }
  const refmods = takeRefmods(m, shots);
  const legacy = shots.some(shot => !shot.scripted && !boundDirector(m, shot));
  if (legacy && refmods.length > MOVIE_LIMITS.refmods) return { blocked: 'wizards.movie.shot.refmodLimit' };
  const parts = batch?.parts ?? sceneParts(shots, toSrc, refmods);
  if ('blocked' in parts) return parts;
  const stray = shots.map(s => !s.scripted && !boundDirector(m, s) && strayRefmodTag(m, s)).find(Boolean);
  if (stray) return { blocked: 'wizards.movie.shot.refmodTag', detail: stray };
  if (parts.pipeline === 'v2v') return { blocked: 'wizards.movie.shot.chainSource' };
  const canvas = movieCanvas(m), own = sceneLoras(m, shots[0]);
  let directorTakes: ReturnType<typeof structuredTakes>;
  try { directorTakes = batch
    ? batch.drafts.map((draft, n) => draft && (boundDirector(m, shots[n]) ? approvedBoundPrompt(shots[n], draft) : draft.take))
    : structuredTakes(m, shots, parts, referenceMode, planned.seconds); }
  catch (error) { return { blocked: 'wizards.movie.shot.scriptError', detail: (error as Error).message }; }
  const plan = { ...planned.plan, ...(resume ? { session: resume.session } : {}), steps: planned.plan.steps.map((s, n) => ({ ...s, action: directorTakes?.[n]?.prompt ?? withTriggers(s.action, own), ...resume?.kept[n] })) };
  const first = shots[0];
  const movieNames = shots.map(s => movieFileStem(m, s));
  return {
    skipped: 0, actualSeconds: planned.seconds,
    handoff: {
      ...(movieNames.some(Boolean) ? { movieNames } : {}),
      wizard: 'movie', strategy: first.id, pipeline: parts.pipeline, source: 'movie', model,
      ...(parts.frames ? { frames: parts.frames } : {}), ...(parts.videoRefs ? { videoRefs: parts.videoRefs } : {}),
      positive: directorTakes?.[0]?.prompt ?? withTriggers(shotPrompt(m, first, shots), own), ...(directorTakes ? { directorTakes } : {}), dials: sceneDials(m, first), refmods: legacy ? refmods : (batch?.effective[0].mods ?? refmods).filter(mod => directorTakes?.[0]?.refmods.some(row => row.name === mod.name)), ...canvas, ...renderSampling(m, first, SHOT_FAMILY, model.name, defaultModel.name), seconds: first.seconds, run, ...(loras.length ? { loras } : {}),
      continuity: { plan, shotIds: chain.ids },
    },
  };
}
