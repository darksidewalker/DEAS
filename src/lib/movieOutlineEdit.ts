/**
 * Editing a planned outline before its scenes are written: which fields may change, which scenes may be added, removed or moved, and the
 * outline as the scene steps get it. Every scene request reads the outline, so a corrected beat or look reaches all scenes after it.
 * Outline scene `n` lands on the movie's scene `n` when the plan is applied, so a scene with something of its own keeps its number.
 * Pure; `MovieOutlineEditor` is the UI.
 */
import { WANTED_LIMITS, familyAt, placedByUser, sceneFiles, type MovieItem, type MovieManifest, type SegmentLimits } from './movieManifest.ts';
import type { PlanMode, PlannedSegment } from './movieStory.ts';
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
/** Why a scene cannot be added, removed or moved there; `n` is the movie scene (1-based) that stands in the way. */
export type OutlineBlock = { why: 'write' | 'only' | 'max' | 'edge' } | { why: 'bound' | 'kept'; n: number };
const movieScenes = (m: MovieManifest): MovieItem[] => m.items.filter(i => i.kind === 'segment');
/**
 * The movie scenes (0-based) that hold something of their own: made, locked, their own inputs, model, LoRAs or Steps/CFG. Another
 * outline scene must not land on them. Media kept *in every scene* do not count: every scene gets them. `m` is the movie as the plan
 * sees it (`withoutPlanPlacements`), so the previous plan's own placements do not count either.
 */
export function outlineBound(m: MovieManifest): number[] {
  const every = new Set((m.media ?? []).filter(x => x.everywhere).map(x => x.path));
  return movieScenes(m).flatMap((i, n) => i.locked || i.state === 'done' || i.model || i.loras?.length || i.sampling || sceneFiles(i).some(p => !every.has(p)) ? [n] : []);
}
/** The first bound movie scene in `from`..`to` (0-based, both included). */
const boundIn = (m: MovieManifest, from: number, to: number): OutlineBlock | undefined => {
  const n = outlineBound(m).find(k => k >= from && k <= to);
  return n === undefined ? undefined : { why: 'bound', n: n + 1 };
};
/** Adding a scene that becomes scene `at` (0-based): it and every later outline scene land one movie scene further on. */
export function outlineAddBlock(o: Outline, m: MovieManifest, mode: PlanMode, at: number): OutlineBlock | undefined {
  const total = o.plan.segments.length;
  if (mode === 'write') return { why: 'write' };
  if (total >= WANTED_LIMITS.scenes) return { why: 'max' };
  return boundIn(m, at, total);
}
/**
 * Removing scene `n`: the later ones land one movie scene earlier and the movie scene at the old end gets none. Applying a plan keeps
 * such a scene when it holds any media (`applyPlan`), so it would stay in the film: that is refused too.
 */
export function outlineRemoveBlock(o: Outline, m: MovieManifest, mode: PlanMode, n: number): OutlineBlock | undefined {
  const total = o.plan.segments.length;
  if (mode === 'write') return { why: 'write' };
  if (total <= 1) return { why: 'only' };
  return boundIn(m, n, total - 1) ?? (movieScenes(m)[total - 1]?.inputs ? { why: 'kept', n: total } : undefined);
}
/** Swapping scene `n` with its neighbour `to`. */
export function outlineMoveBlock(o: Outline, m: MovieManifest, mode: PlanMode, n: number, to: number): OutlineBlock | undefined {
  if (mode === 'write') return { why: 'write' };
  if (to < 0 || to >= o.plan.segments.length) return { why: 'edge' };
  return boundIn(m, Math.min(n, to), Math.max(n, to));
}

export interface OutlineChange {
  outline: Outline;
  /** For every scene of the new outline, where it stood before (0-based); null for an added one. */
  from: (number | null)[];
  /** Scenes (1-based) whose seamless transition is not possible where they are now and became a cut. */
  cut: number[];
  /** A scene with a seamless join or a blend is the first one now, so its transition was removed. */
  opened: boolean;
  /** Pool media (indices) the planner had placed only in the removed scene. */
  orphaned: number[];
}
/** The outline with its scenes in the order of `from`, transitions fixed where the new order cannot have them. */
function rearranged(o: Outline, m: MovieManifest, from: (number | null)[], added?: PlannedSegment): OutlineChange {
  const old = o.plan.segments, cut: number[] = [];
  let opened = false;
  const segments = from.map((i, n) => {
    const s = i === null ? added! : old[i];
    if (n === 0 && (s.continuous || s.blend)) {
      opened = true;
      const { blend: _b, ...rest } = s;
      return { ...rest, continuous: false };
    }
    if (n > 0 && s.continuous && !canBeSeamless(m, n)) { cut.push(n + 1); return { ...s, continuous: false }; }
    return s;
  });
  const placed = new Set(segments.flatMap(s => s.inputs ?? []).map(i => i.media));
  const orphaned = [...new Set(old.filter((_, i) => !from.includes(i)).flatMap(s => s.inputs ?? []).map(i => i.media))]
    .filter(k => { const x = m.media?.[k]; return !!x && !placed.has(k) && !x.everywhere && !placedByUser(m, x.path).length; });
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
  const from = order(o); [from[n], from[to]] = [from[to], from[n]];
  return rearranged(o, m, from);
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
    if (resized && /^(Scene lengths adjusted to |The scenes make )/.test(w)) return [];
    if (counted && /^The plan has \d+ scenes but /.test(w)) return [];
    if (added && /^(The plan did not say where |Not placed in any scene: )/.test(w)) return [];
    const scene = from && /^Segment (\d+): /.exec(w);
    if (!scene) return [w];
    const n = from.indexOf(Number(scene[1]) - 1);
    return n < 0 ? [] : [`Segment ${n + 1}: ${w.slice(scene[0].length)}`];
  });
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
