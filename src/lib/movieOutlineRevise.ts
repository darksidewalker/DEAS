/**
 * Changing a planned outline by an instruction ("make the ending happier"): the request that returns the revised outline, the check of
 * the answer and what differs, for the person to accept or reject. Every scene of the answer says which scene it comes from, so written
 * texts and made clips can follow their scene; what the answer leaves out stays as it is, word for word. Pure.
 */
import { arrangeScenes, type MovieManifest, type SegmentLimits } from './movieManifest.ts';
import { checkPlan, extractJson, fitPlan, type PlanMode, type PlannedSegment } from './movieStory.ts';
import { readCast, readStyle, textSize, transitionOf, type CastEntry, type Outline } from './moviePlanSteps.ts';
import { OUTLINE_LIMITS, followOrder, orderProblem, outlineChained, outlineFixed, sameOrder } from './movieOutlineEdit.ts';

export const INSTRUCTION_MAX = 1000;
export interface OutlineRevision { outline: Outline; /** For every scene, the scene it comes from (0-based); null for a new one. */ from: (number | null)[]; warnings: string[] }
export interface RevisionCheck { revision?: OutlineRevision; errors: string[] }

const segs = (m: MovieManifest) => m.items.filter(i => i.kind === 'segment');
const clip = (s: string, n: number) => s.length > n ? `${s.slice(0, n - 1).trimEnd()}…` : s;
const word = (s: PlannedSegment, n: number) => { const t = transitionOf(s, n); return t === 'first' ? 'cut' : t; };
/** The name (`m1`, `m2`, …) the media have in one request, by path. */
const mediaIds = (m: MovieManifest) => new Map((m.media ?? []).map((x, n) => [x.path, `m${n + 1}`]));

/** The request: the idea, the outline as it is and the instruction. `m` is the movie as the plan sees it (in the outline's order). */
export function reviseRequest(m: MovieManifest, o: Outline, limits: SegmentLimits, mode: PlanMode, instruction: string): { system: string; user: string; chars: number; size: number } {
  const list = o.plan.segments, pool = mode === 'suggest' ? m.media ?? [] : [], ids = mediaIds(m), scenes = segs(m);
  const system = [
    'You are a film planner. You get the outline of a film and one instruction from the user. Answer with the revised outline as one JSON object only, no prose and no code fence.',
    `Schema: {"lore"?: string, "style"?: string, "cast"?: [{"name": string, "look": string}], "segments": [{"from": number | null, "title"?: string, "beat"?: string${mode === 'suggest' ? `, "seconds"?: number, "transition"?: "cut" | "seamless" | "blend"${pool.length ? ', "inputs"?: [{"media": string, "role": "reference" | "first" | "last"}]' : ''}` : ''}}]}.`,
    'Change only what the instruction asks for and what must change with it so that the story stays one plausible film. "segments" lists every scene of the revised film in order. "from" is the number of the scene it comes from, or null for a new scene. A scene that stays as it is is written as {"from": 3} and nothing else; in a changed scene give only the fields that change. A new scene needs all fields.',
    'Leave out "lore" (the story bible, at most 250 words), "style" (at most 30 words) and "cast" when they stay as they are; a changed "cast" is given in full. "beat" says in one or two sentences (at most 40 words) what happens and who is in it, using the cast names.',
    mode === 'write'
      ? `The scenes are the user's own: keep exactly these ${list.length} scenes in this order. Their lengths and transitions cannot change.`
      : `Scenes may be added, removed and moved when the instruction needs it. Each scene is ${limits.min}-${limits.max} seconds in steps of ${limits.step ?? 0.1}.${pool.length ? ' Media stay with their scene; give "inputs" only for a scene whose media change.' : ''}${m.render?.family ? ' This film is made with the LTX video model: never use "seamless", and place pictures only as "first" or "last".' : ''}`,
  ].join('\n');
  const fixed = mode === 'write' ? [] : list.flatMap((_, n) => outlineFixed(m, mode, n) ? [n + 1] : []);
  const rules = mode === 'write' ? [] : [
    ...(fixed.length ? [`Scenes ${fixed.join(', ')} are already made: their length and transition stay.`] : []),
    ...list.flatMap((_, n) => scenes[n]?.locked ? [`Scene ${n + 1} is locked and must stay in the film.`] : []),
    ...list.flatMap((_, n) => outlineChained(m, n) ? [`Scene ${n + 1} must stay directly after scene ${n}.`] : []),
  ];
  const user = [
    `Title: ${m.title}`, '', 'Story idea:', m.items.find(i => i.id === 'brief')?.text ?? '',
    ...(pool.length ? ['', 'Media:', ...pool.map(x => `${ids.get(x.path)}. ${x.media === 'image' ? 'picture' : x.media === 'video' ? 'clip' : 'sound'}${x.note?.trim() ? ` — ${clip(x.note.trim(), 300)}` : ''}${x.everywhere ? ' (in every scene; do not place it)' : ''}`)] : []),
    '', 'Outline:', JSON.stringify({
      lore: o.plan.lore, ...(o.style ? { style: o.style } : {}), cast: o.cast,
      segments: list.map((s, n) => ({ s, n, inputs: s.inputs?.filter(i => ids.has(i.media)) ?? [] })).map(({ s, n, inputs }) => ({ scene: n + 1, title: s.title, beat: s.prompt, seconds: s.seconds, transition: word(s, n), ...(pool.length && inputs.length ? { inputs: inputs.map(i => ({ media: ids.get(i.media), role: i.role })) } : {}) })),
    }),
    ...(rules.length ? ['', ...rules] : []),
    '', `Instruction: ${instruction.trim()}`,
  ].join('\n');
  return { system, user, chars: system.length + user.length, size: textSize(system) + textSize(user) };
}

/** The scene each answered scene comes from: its number, else (small models forget it) the same title, else the same place when the count is the same. */
function sources(list: readonly Record<string, unknown>[], base: Outline, errors: string[]): (number | null)[] {
  const old = base.plan.segments, used = new Set<number>(), missing = new Set<number>();
  const out = list.map((s, n): number | null => {
    if (s.from === undefined) { missing.add(n); return null; }
    if (s.from === null) return null;
    const k = Number(s.from) - 1;
    if (!Number.isInteger(k) || k < 0 || k >= old.length) { errors.push(`Segment ${n + 1}: "from" names no scene of the outline (1-${old.length}, or null for a new scene).`); return null; }
    // One scene split into two: the first keeps what belongs to it.
    if (used.has(k)) return null;
    used.add(k);
    return k;
  });
  const claim = (n: number, k: number) => { if (k >= 0 && !used.has(k)) { used.add(k); out[n] = k; missing.delete(n); } };
  const title = (s: unknown) => typeof s === 'string' ? s.trim().toLowerCase() : '';
  for (const n of [...missing]) if (title(list[n].title)) claim(n, old.findIndex((s, k) => !used.has(k) && title(s.title) === title(list[n].title)));
  if (list.length === old.length) for (const n of [...missing]) claim(n, n);
  return out;
}
const filled = (v: unknown): v is string => typeof v === 'string' && !!v.trim();
const sameSegment = (a: PlannedSegment, b: PlannedSegment) =>
  a.title === b.title && a.prompt === b.prompt && a.seconds === b.seconds && a.continuous === b.continuous && a.blend === b.blend && JSON.stringify(a.inputs ?? []) === JSON.stringify(b.inputs ?? []);

/** Validates a revised outline against the one it was asked for. Scene count and total length follow the answer, not *Scenes* or *Film length*. */
export function checkRevision(raw: unknown, base: Outline, m: MovieManifest, limits: SegmentLimits, mode: PlanMode): RevisionCheck {
  const o = raw as Record<string, unknown> | null, old = base.plan.segments, errors: string[] = [], warnings: string[] = [];
  if (!o || typeof o !== 'object' || Array.isArray(o)) return { errors: ['The outline is not an object.'] };
  const given = o.segments === undefined ? old.map((_, n) => ({ from: n + 1 })) : o.segments;
  if (!Array.isArray(given) || !given.length || given.some(s => !s || typeof s !== 'object')) return { errors: ['"segments" must be a non-empty list of scenes.'] };
  const list = given as Record<string, unknown>[], from = sources(list, base, errors);
  if (errors.length) return { errors };
  if (mode === 'write' && !sameOrder(from, old.length)) return { errors: [`Keep exactly the ${old.length} given scenes in their order.`] };
  const wrong = orderProblem(m, old.length, from);
  if (wrong && 'n' in wrong) return { errors: [wrong.why === 'locked' ? `Scene ${wrong.n} is locked and must stay in the film.` : `Scene ${wrong.n} must stay directly after scene ${wrong.n - 1}.`] };
  const then = arrangeScenes(m, followOrder(undefined, m, old.length, from));
  const segments = list.map((s, n) => {
    const k = from[n], was = k === null ? undefined : old[k], keep = k !== null && outlineFixed(m, mode, k);
    const beat = filled(s.beat) ? s.beat : s.prompt;
    const transition = !was || (s.transition !== undefined && s.transition !== null && !keep) ? s.transition ?? 'cut' : word(was, k!);
    return {
      title: filled(s.title) ? s.title : was?.title, prompt: filled(beat) ? clip(beat.trim(), OUTLINE_LIMITS.beat) : was?.prompt,
      seconds: was && (keep || s.seconds === undefined || s.seconds === null) ? was.seconds : s.seconds,
      transition, ...(transition === 'blend' && was?.blend ? { blend: was.blend } : {}), ...(Array.isArray(s.inputs) ? { inputs: s.inputs } : {}),
    };
  });
  const lore = filled(o.lore) ? clip(o.lore.trim(), OUTLINE_LIMITS.lore) : base.plan.lore;
  const check = checkPlan({ lore, segments }, then, limits, mode);
  if (!check.plan) return { errors: check.errors };
  const plan = fitPlan(then, check.plan), names = mediaIds(m);
  const next = plan.segments.map((s, n): PlannedSegment => {
    const was = from[n] === null ? undefined : old[from[n]!], given = segments[n].inputs?.map(x => (x as { media?: unknown } | null)?.media);
    // Media stay with their scene. `checkPlan` also places media nobody asked it to place; the finished plan does that and says so.
    const inputs = given ? s.inputs?.filter(i => given.includes(names.get(i.media))) : was?.inputs;
    const { inputs: _i, ...rest } = s, seg = { ...rest, ...(inputs?.length ? { inputs } : {}) };
    return was && sameSegment(was, seg) ? was : seg;
  });
  const read = o.cast === undefined || o.cast === null ? [] : readCast(o.cast, warnings);
  const cast = Array.isArray(o.cast) && (read.length || !o.cast.length) ? read : base.cast;
  const style = readStyle(o.style) ?? base.style;
  const notes = check.warnings.filter(w => !/^(The plan did not say where |Not placed in any scene: |The plan has \d+ scenes but )/.test(w));
  return {
    revision: { outline: { plan: { ...base.plan, lore, segments: next }, cast, ...(style ? { style } : {}) }, from, warnings: [...notes, ...warnings] },
    errors: [],
  };
}
export const parseRevision = (answer: string, base: Outline, m: MovieManifest, limits: SegmentLimits, mode: PlanMode): RevisionCheck => {
  try { return checkRevision(extractJson(answer), base, m, limits, mode); } catch (e) { return { errors: [e instanceof Error ? e.message : String(e)] }; }
};

/** `moved`: the scene stands in another order among the scenes that stay (not just another number because one was added or removed). */
export interface RevisionRow { n: number; status: 'new' | 'changed' | 'same'; moved: boolean; scene: PlannedSegment; from: number | null; before?: PlannedSegment }
export interface RevisionDiff {
  /** Nothing differs at all. */
  same: boolean;
  lore: boolean; style: boolean;
  cast: { entry: CastEntry; before?: CastEntry }[]; castRemoved: string[];
  rows: RevisionRow[];
  /** Scenes (0-based, in the old outline) that would go. */
  removed: number[];
}
/** What accepting a revision would change in the outline. */
export function outlineDiff(base: Outline, r: Pick<OutlineRevision, 'outline' | 'from'>): RevisionDiff {
  const old = base.plan.segments, kept = r.from.filter((i): i is number => i !== null), sorted = [...kept].sort((a, b) => a - b);
  const rows = r.outline.plan.segments.map((scene, n): RevisionRow => {
    const from = r.from[n];
    if (from === null) return { n: n + 1, status: 'new', moved: false, scene, from };
    const same = sameSegment(old[from], scene);
    return { n: n + 1, status: same ? 'same' : 'changed', moved: sorted[kept.indexOf(from)] !== from, scene, from, ...(same ? {} : { before: old[from] }) };
  });
  const key = (c: CastEntry) => c.name.trim().toLowerCase();
  const cast = r.outline.cast.flatMap(entry => { const before = base.cast.find(c => key(c) === key(entry)); return before && before.look === entry.look && before.name === entry.name ? [] : [{ entry, ...(before ? { before } : {}) }]; });
  const castRemoved = base.cast.filter(c => c.name.trim() && !r.outline.cast.some(x => key(x) === key(c))).map(c => c.name);
  const lore = base.plan.lore !== r.outline.plan.lore, style = (base.style ?? '') !== (r.outline.style ?? '');
  const removed = old.flatMap((_, n) => r.from.includes(n) ? [] : [n]);
  return { same: !lore && !style && !cast.length && !castRemoved.length && !removed.length && rows.every(x => x.status === 'same' && !x.moved), lore, style, cast, castRemoved, rows, removed };
}
