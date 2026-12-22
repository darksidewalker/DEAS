/**
 * Editing a planned outline before its scenes are written: which fields may change, and the outline as the scene steps get it. Every
 * scene request reads the outline, so a corrected beat or look reaches all scenes after it. Pure; `MovieOutlineEditor` is the UI.
 */
import { familyAt, type MovieManifest, type SegmentLimits } from './movieManifest.ts';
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
