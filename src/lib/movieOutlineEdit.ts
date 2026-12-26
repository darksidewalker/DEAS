/**
 * Editing a planned outline while nothing is being written: which fields may change, which scenes may be added, removed or moved, and the
 * outline as the scene steps get it. Every scene request reads the outline, so a corrected beat or look reaches all scenes after it.
 * Outline scene `n` lands on the movie's scene `n` when the plan is applied; after a change of the order it takes its movie scene along
 * (`SceneOrder`), with its made clip and its own inputs. The movie itself only changes when the plan is applied.
 * Pure; `MovieOutlineEditor` is the UI.
 */
import { WANTED_LIMITS, arrangeScenes, familyAt, placedByUser, sceneFiles, type MovieItem, type MovieManifest, type SceneOrder, type SegmentLimits } from './movieManifest.ts';
import { mediumAt, type PlanMode, type PlannedSegment } from './movieStory.ts';
import { transitionOf, type CastEntry, type Outline, type Transition } from './moviePlanSteps.ts';

/** Input lengths: room for a correction while a scene request still fits a small context window. */
export const OUTLINE_LIMITS = { lore: 4000, style: 300, name: 80, look: 600, title: 200, beat: 600 } as const;
const clean = (s: string) => s.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, '').trim();
const oneLine = (s: string) => clean(s.replace(/\s+/g, ' '));

/** A length on the model's grid, within its limits. */
export const snapSeconds = (v: number, limits: SegmentLimits): number => {
  const step = limits.step ?? 0.1;
  return Math.round(Math.min(limits.max, Math.max(limits.min, limits.min + Math.round((v - limits.min) / step) * step)) * 1000) / 1000;
};
/** Whether scene `n` keeps its length and transition: the user's own scenes when only writing, and made or locked ones always. */
export function outlineFixed(m: MovieManifest, mode: PlanMode, n: number): boolean {
  const cur = m.items.filter(i => i.kind === 'segment')[n];
  return mode === 'write' || !!cur && (!!cur.locked || cur.state === 'done');
}
/** A seamless join needs a scene before it and MiniMax H3 on both sides. */
export const canBeSeamless = (m: MovieManifest, n: number): boolean => n > 0 && !familyAt(m, n) && !familyAt(m, n - 1);

export const editOutlineScene = (o: Outline, n: number, patch: Partial<Pick<PlannedSegment, 'title' | 'prompt' | 'seconds'>>): Outline =>
  ({ ...o, plan: { ...o.plan, segments: o.plan.segments.map((s, k) => k === n ? { ...s, ...patch } : s) } });
export const editOutlineCast = (o: Outline, n: number, patch: Partial<CastEntry>): Outline =>
  ({ ...o, cast: o.cast.map((c, k) => k === n ? { ...c, ...patch } : c) });
/** Sets how the film goes into scene `n`; a blend keeps its length (1 s for a new one). */
export function setOutlineTransition(o: Outline, n: number, kind: Exclude<Transition, 'first'>): Outline {
  return { ...o, plan: { ...o.plan, segments: o.plan.segments.map((s, k) => {
    if (k !== n || n === 0) return s;
    const { blend, ...rest } = s;
    return { ...rest, continuous: kind === 'seamless', ...(kind === 'blend' ? { blend: blend ?? 1 } : {}) };
  }) } };
}
/** Why a scene cannot be added, removed or moved there; `n` is the scene (1-based) that stands in the way. */
export type OutlineBlock = { why: 'write' | 'only' | 'max' | 'edge' } | { why: 'chain' | 'locked'; n: number };
const movieScenes = (m: MovieManifest): MovieItem[] => m.items.filter(i => i.kind === 'segment');
/** Whether movie scene `n` is made or locked and continues the clip before it: the two stay together. `m` is the movie in the outline's order. */
export function outlineChained(m: MovieManifest, n: number): boolean {
  const s = movieScenes(m)[n];
  return n > 0 && !!s?.continuous && (!!s.locked || s.state === 'done');
}
/** The first and last scene (0-based) that move together with scene `n`. */
function unit(m: MovieManifest, n: number): [number, number] {
  let a = n, b = n;
  while (outlineChained(m, a)) a--;
  while (outlineChained(m, b + 1)) b++;
  return [a, b];
}
/** What would leave the movie with outline scene `n` besides its beat: a clip made of it, your own inputs, its own model, LoRAs or Steps/CFG. */
export type SceneLoss = 'text' | 'clip' | 'inputs' | 'settings';
/** `m` is the movie as the plan sees it (in its order, without the previous plan's media placements). Media kept *in every scene* do not count. */
export function sceneLosses(m: MovieManifest, n: number, written = false): SceneLoss[] {
  const every = new Set((m.media ?? []).filter(x => x.everywhere).map(x => x.path)), i = movieScenes(m)[n];
  return [
    ...(written ? ['text' as const] : []),
    ...(i?.revisions.some(r => r.result) ? ['clip' as const] : []),
    ...(i && sceneFiles(i).some(p => !every.has(p)) ? ['inputs' as const] : []),
    ...(i && (i.model || i.loras?.length || i.sampling) ? ['settings' as const] : []),
  ];
}
/** Adding a scene that becomes scene `at` (0-based). */
export function outlineAddBlock(o: Outline, m: MovieManifest, mode: PlanMode, at: number): OutlineBlock | undefined {
  if (mode === 'write') return { why: 'write' };
  if (o.plan.segments.length >= WANTED_LIMITS.scenes) return { why: 'max' };
  return outlineChained(m, at) ? { why: 'chain', n: at + 1 } : undefined;
}
/** Removing scene `n`: its movie scene leaves with it. */
export function outlineRemoveBlock(o: Outline, m: MovieManifest, mode: PlanMode, n: number): OutlineBlock | undefined {
  if (mode === 'write') return { why: 'write' };
  if (o.plan.segments.length <= 1) return { why: 'only' };
  if (movieScenes(m)[n]?.locked) return { why: 'locked', n: n + 1 };
  return outlineChained(m, n + 1) ? { why: 'chain', n: n + 2 } : undefined;
}
/** Moving scene `n` one place towards `to`, past the scene there (and with it, or past, a whole made seamless chain). */
export function outlineMoveBlock(o: Outline, m: MovieManifest, mode: PlanMode, n: number, to: number): OutlineBlock | undefined {
  const total = o.plan.segments.length;
  if (mode === 'write') return { why: 'write' };
  const [a, b] = unit(m, n);
  if (b >= total) return { why: 'chain', n: total + 1 };
  if (to < n ? a === 0 : b + 1 >= total) return { why: 'edge' };
  return to > n && unit(m, b + 1)[1] >= total ? { why: 'chain', n: total + 1 } : undefined;
}
/** The first scene an order (`OutlineChange.from`) must not remove (locked) or separate from the clip it continues. */
export function orderProblem(m: MovieManifest, total: number, from: readonly (number | null)[]): OutlineBlock | undefined {
  const scenes = movieScenes(m);
  for (let n = 0; n < Math.max(total, scenes.length); n++) {
    const at = from.indexOf(n);
    if (n < total && at < 0 && scenes[n]?.locked) return { why: 'locked', n: n + 1 };
    // A scene behind the outline's stays right behind it.
    if (outlineChained(m, n) && (n < total ? at >= 0 && from[at - 1] !== n - 1 : n === total && from[from.length - 1] !== n - 1)) return { why: 'chain', n: n + 1 };
  }
  return undefined;
}
/** Where the outline's scenes land after a change (`from`); `order`: where they landed before (by position when there is none). */
export function followOrder(order: SceneOrder | undefined, m: MovieManifest, total: number, from: readonly (number | null)[]): SceneOrder {
  const was = order?.lands ?? Array.from({ length: total }, (_, n) => movieScenes(m)[n]?.id ?? null);
  return {
    lands: from.map(i => i === null ? null : was[i] ?? null),
    dropped: [...order?.dropped ?? [], ...was.filter((id, n): id is string => !!id && !from.includes(n))],
  };
}
/** Whether an order adds, removes or moves nothing. */
export const sameOrder = (from: readonly (number | null)[], total: number): boolean => from.length === total && from.every((i, n) => i === n);

export interface OutlineChange {
  outline: Outline;
  /** For every scene of the new outline, where it stood before (0-based); null for an added one. */
  from: (number | null)[];
  /** Scenes (1-based) whose seamless transition is not possible where they are now and became a cut. */
  cut: number[];
  /** A scene with a seamless join or a blend is the first one now, so its transition was removed. */
  opened: boolean;
  /** Pool media (paths) the planner had placed only in the removed scene. */
  orphaned: string[];
}
/** The outline with its scenes in the order of `from`, transitions fixed where the new order cannot have them. */
function rearranged(o: Outline, m: MovieManifest, from: (number | null)[], added?: PlannedSegment): OutlineChange {
  const old = o.plan.segments, cut: number[] = [], then = arrangeScenes(m, followOrder(undefined, m, old.length, from));
  let opened = false;
  const segments = from.map((i, n) => {
    const s = i === null ? added! : old[i];
    if (n === 0 && (s.continuous || s.blend)) {
      opened = true;
      const { blend: _b, ...rest } = s;
      return { ...rest, continuous: false };
    }
    if (n > 0 && s.continuous && !canBeSeamless(then, n)) { cut.push(n + 1); return { ...s, continuous: false }; }
    return s;
  });
  const placed = new Set(segments.flatMap(s => s.inputs ?? []).map(i => i.media));
  const orphaned = [...new Set(old.filter((_, i) => !from.includes(i)).flatMap(s => s.inputs ?? []).map(i => i.media))]
    .filter(k => { const x = mediumAt(m, k); return !!x && !placed.has(k) && !x.everywhere && !placedByUser(m, x.path).length; });
  return { outline: { ...o, plan: { ...o.plan, segments } }, from, cut, opened, orphaned };
}
const order = (o: Outline) => o.plan.segments.map((_, n): number | null => n);
/** An empty scene (a cut, no media) at position `at`; it needs a title and a text before the scenes can be written. */
export function addOutlineScene(o: Outline, m: MovieManifest, mode: PlanMode, at: number, seconds: number): OutlineChange | undefined {
  if (outlineAddBlock(o, m, mode, at)) return undefined;
  const from = order(o); from.splice(at, 0, null);
  return rearranged(o, m, from, { title: '', prompt: '', seconds, continuous: false, dialogue: [] });
}
export function removeOutlineScene(o: Outline, m: MovieManifest, mode: PlanMode, n: number): OutlineChange | undefined {
  return outlineRemoveBlock(o, m, mode, n) ? undefined : rearranged(o, m, order(o).filter(i => i !== n));
}
export function moveOutlineScene(o: Outline, m: MovieManifest, mode: PlanMode, n: number, to: number): OutlineChange | undefined {
  if (outlineMoveBlock(o, m, mode, n, to)) return undefined;
  const [a, b] = unit(m, n), all = order(o);
  if (to < n) { const [c] = unit(m, a - 1); return rearranged(o, m, [...all.slice(0, c), ...all.slice(a, b + 1), ...all.slice(c, a), ...all.slice(b + 1)]); }
  const [, d] = unit(m, b + 1);
  return rearranged(o, m, [...all.slice(0, a), ...all.slice(b + 1, d + 1), ...all.slice(a, b + 1), ...all.slice(d + 1)]);
}
const outlineSeconds = (o: Outline) => Math.round(o.plan.segments.reduce((a, s) => a + s.seconds, 0) * 1000) / 1000;
/**
 * The outline's warnings after an edit, so that none of them states a scene number, a scene count or a total length that no longer
 * holds; `from` is `OutlineChange.from` when scenes were added, removed or moved. `Segment n` notes follow their scene and go with a
 * removed one; notes about the total go when it changed; notes about "every scene" or "any scene" go when a scene was added. The
 * finished plan is checked again, so a note dropped here comes back there if it still applies. The texts are those of
 * `movieStory.ts::checkPlan` and `moviePlanSteps.ts::checkOutline` (held to them by `tests/movieOutlineEdit.test.ts`).
 */
export function followOutlineWarnings(warnings: readonly string[], before: Outline, after: Outline, from?: readonly (number | null)[]): string[] {
  const counted = after.plan.segments.length !== before.plan.segments.length;
  const resized = counted || outlineSeconds(after) !== outlineSeconds(before);
  const added = !!from?.includes(null);
  return warnings.flatMap(w => {
    if (resized && /^(Scene lengths (adjusted|fitted) to |The scenes make |The film would be |The planner made )/.test(w)) return [];
    if (from && w.startsWith('Continuity review of scenes ')) return [];
    if (counted && /^The plan has \d+ scenes but /.test(w)) return [];
    if (added && /^(The plan did not say where |Not placed in any scene: )/.test(w)) return [];
    const scene = from && /^Segment (\d+): /.exec(w);
    if (!scene) return [w];
    const n = from.indexOf(Number(scene[1]) - 1);
    return n < 0 ? [] : [`Segment ${n + 1}: ${w.slice(scene[0].length)}`];
  });
}
/**
 * The outline of *Plan from my scenes* with the lengths and transitions the movie's scenes have now: they are the user's, also when they
 * change on the timeline while the plan is stopped. A suggested outline has its own and is returned as it is.
 */
export function withMovieTimes(o: Outline, m: MovieManifest, mode: PlanMode): Outline {
  if (mode !== 'write') return o;
  const scenes = movieScenes(m);
  let changed = false;
  const segments = o.plan.segments.map((s, n) => {
    const cur = scenes[n];
    if (!cur) return s;
    const seconds = cur.seconds ?? s.seconds, continuous = n > 0 && !!cur.continuous, blend = n > 0 && !continuous ? cur.blend : undefined;
    if (seconds === s.seconds && continuous === s.continuous && blend === s.blend) return s;
    changed = true;
    const { blend: _b, ...rest } = s;
    return { ...rest, seconds, continuous, ...(blend ? { blend } : {}) };
  });
  return changed ? { ...o, plan: { ...o.plan, segments } } : o;
}
/** The scenes (1-based) that lack a title or a text; the outline cannot be written out before they have one. */
export const outlineGaps = (o: Outline): number[] => o.plan.segments.flatMap((s, n) => clean(s.title) && clean(s.prompt) ? [] : [n + 1]);

/**
 * The edited outline as the scene steps and the story text take it: trimmed, lengths on the grid, style and cast on one line each (the
 * story text keeps them as `Style: …` and `- name: look` lines), cast entries without a name or look left out, no impossible seam.
 */
export function finishOutline(o: Outline, m: MovieManifest, limits: SegmentLimits, mode: PlanMode): Outline {
  const style = oneLine(o.style ?? '');
  return {
    plan: { ...o.plan, lore: clean(o.plan.lore), segments: o.plan.segments.map((s, n) => ({
      ...s, title: clean(s.title), prompt: clean(s.prompt),
      ...(outlineFixed(m, mode, n) ? {} : { seconds: snapSeconds(s.seconds, limits), continuous: transitionOf(s, n) === 'seamless' && canBeSeamless(m, n) }),
    })) },
    cast: o.cast.map(c => ({ name: oneLine(c.name.replace(/:/g, ' ')), look: oneLine(c.look) })).filter(c => c.name && c.look),
    ...(style ? { style } : {}),
  };
}
