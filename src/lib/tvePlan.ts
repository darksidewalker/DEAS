import type { TvePref } from '../features/studio/TvePostControls';

/** Pure TVE processing-plan model (PLAN P-09a): per-item plan state, reducer, chip summaries and plan builder. No React, no IPC. */

/** Seconds; end > start >= 0. Until a standalone cut stage exists, the trim rides along in the final export. */
export interface PlanCut { start: number; end: number }
/** `exported`: export this video even with nothing else planned (P-09b2b — what Send to TVE Finish asks for). */
export interface PlanItem { key: string; path: string; name: string; cut: PlanCut | null; enhance: TvePref | null; group: string | null; audio: boolean; exported: boolean }
export interface TvePlanState { items: PlanItem[]; watermark: boolean; next: number }
export const emptyPlan: TvePlanState = { items: [], watermark: false, next: 0 };

export type PlanAction =
  /** Keys `p${next}`, next increments per item; audio true, everything else null. */
  | { type: 'add'; items: { path: string; name: string; exported?: boolean }[] }
  | { type: 'remove'; key: string }
  /** Clamp to bounds. */
  | { type: 'move'; key: string; by: number }
  /** Invalid cut (non-finite, start<0, end<=start) leaves state unchanged (same object). */
  | { type: 'cut'; key: string; cut: PlanCut | null }
  | { type: 'enhance'; key: string; enhance: TvePref | null }
  /** '' is treated as null; trimmed; max 40 chars (longer: unchanged state). */
  | { type: 'group'; key: string; group: string | null }
  | { type: 'audio'; key: string; audio: boolean }
  | { type: 'exported'; key: string; exported: boolean }
  | { type: 'watermark'; on: boolean }
  /** Drop items whose path is in the list. */
  | { type: 'removePaths'; paths: string[] }
  /** Items with path===from get path=to and name = last segment of `to` split on / or \. */
  | { type: 'relocate'; from: string; to: string };

const validCut = (c: PlanCut): boolean =>
  Number.isFinite(c.start) && Number.isFinite(c.end) && c.start >= 0 && c.end > c.start;

const hasKey = (state: TvePlanState, key: string): boolean => state.items.some(i => i.key === key);

const replace = (state: TvePlanState, key: string, patch: Partial<PlanItem>): TvePlanState => {
  const index = state.items.findIndex(i => i.key === key);
  if (index < 0) return state;
  const items = state.items.slice();
  items[index] = { ...items[index], ...patch };
  return { ...state, items };
};

export function planReducer(state: TvePlanState, action: PlanAction): TvePlanState {
  switch (action.type) {
    case 'add': {
      let next = state.next;
      const items = action.items.map(({ path, name, exported }) => ({
        key: `p${next++}`, path, name, cut: null, enhance: null, group: null, audio: true, exported: exported === true,
      }));
      return items.length === 0 ? state : { ...state, next, items: [...state.items, ...items] };
    }
    case 'remove':
      return hasKey(state, action.key)
        ? { ...state, items: state.items.filter(i => i.key !== action.key) }
        : state;
    case 'move': {
      const index = state.items.findIndex(i => i.key === action.key);
      if (index < 0) return state;
      const target = Math.max(0, Math.min(state.items.length - 1, index + action.by));
      if (target === index) return state;
      const items = state.items.slice();
      const [item] = items.splice(index, 1);
      items.splice(target, 0, item);
      return { ...state, items };
    }
    case 'cut':
      if (!hasKey(state, action.key)) return state;
      if (action.cut !== null && !validCut(action.cut)) return state;
      return replace(state, action.key, { cut: action.cut });
    case 'enhance':
      return hasKey(state, action.key) ? replace(state, action.key, { enhance: action.enhance }) : state;
    case 'group': {
      if (!hasKey(state, action.key)) return state;
      if (action.group === null) return replace(state, action.key, { group: null });
      const trimmed = action.group.trim();
      if (trimmed.length > 40) return state;
      return replace(state, action.key, { group: trimmed === '' ? null : trimmed });
    }
    case 'audio':
      return hasKey(state, action.key) ? replace(state, action.key, { audio: action.audio }) : state;
    case 'exported':
      return hasKey(state, action.key) ? replace(state, action.key, { exported: action.exported }) : state;
    case 'watermark':
      return state.watermark === action.on ? state : { ...state, watermark: action.on };
    case 'removePaths': {
      const paths = new Set(action.paths);
      return state.items.some(i => paths.has(i.path))
        ? { ...state, items: state.items.filter(i => !paths.has(i.path)) }
        : state;
    }
    case 'relocate': {
      if (!state.items.some(i => i.path === action.from)) return state;
      const name = action.to.split(/[/\\]/).pop() ?? '';
      return { ...state, items: state.items.map(i => (i.path === action.from ? { ...i, path: action.to, name } : i)) };
    }
  }
}

export interface PlanChip { stage: 'cut' | 'enhance' | 'assemble' | 'finish'; key: string; values?: Record<string, string | number> }

/** File name without directory and without extension ('models/upscale/4x_Foo.pth' -> '4x_Foo'). */
const modelBase = (p: string): string => {
  const base = p.split(/[/\\]/).pop() ?? '';
  const dot = base.lastIndexOf('.');
  return dot > 0 ? base.slice(0, dot) : base;
};

/** Enabled enhancement parts only, in pipeline order; no values key when there are none. */
export function enhanceChips(p: TvePref): PlanChip[] {
  const chips: PlanChip[] = [];
  if (p.relayVsr) chips.push({ stage: 'enhance', key: 'studio.tve.plan.chip.relay', values: { scale: p.relayScale } });
  if (p.upscaleModel) chips.push({ stage: 'enhance', key: 'studio.tve.plan.chip.upscale', values: { model: modelBase(p.upscaleModel) } });
  if (p.rtxUpscale) chips.push({ stage: 'enhance', key: 'studio.tve.plan.chip.rtxUpscale', values: { scale: p.rtxScale } });
  if (p.denoise) chips.push({ stage: 'enhance', key: 'studio.tve.plan.chip.denoise' });
  if (p.deblur) chips.push({ stage: 'enhance', key: 'studio.tve.plan.chip.deblur' });
  if (p.frameGen) chips.push({
    stage: 'enhance',
    key: p.engine === 'rife' ? 'studio.tve.plan.chip.rife' : 'studio.tve.plan.chip.frameGen',
    values: { multiplier: p.multiplier },
  });
  if (p.loop) chips.push({ stage: 'enhance', key: 'studio.tve.plan.chip.loop' });
  return chips;
}

/** True when cut, enhance, group, !audio, an explicit export, or the global watermark is set for the item. */
export function isPlanned(item: PlanItem, state: TvePlanState): boolean {
  return item.exported || item.cut !== null || item.enhance !== null || item.group !== null || !item.audio || state.watermark;
}

/** Unplanned item returns []. Otherwise: trim, enhance chips, group chip, then finish chips (silence, watermark, export). */
export function itemChips(item: PlanItem, state: TvePlanState): PlanChip[] {
  if (!isPlanned(item, state)) return [];
  const chips: PlanChip[] = [];
  if (item.cut) chips.push({ stage: 'cut', key: 'studio.tve.plan.chip.trim', values: { start: item.cut.start.toFixed(1), end: item.cut.end.toFixed(1) } });
  if (item.enhance) chips.push(...enhanceChips(item.enhance));
  if (item.group) chips.push({ stage: 'assemble', key: 'studio.tve.plan.chip.group', values: { group: item.group, size: state.items.filter(i => i.group === item.group).length } });
  if (!item.audio) chips.push({ stage: 'finish', key: 'studio.tve.plan.chip.silence' });
  if (state.watermark) chips.push({ stage: 'finish', key: 'studio.tve.plan.chip.watermark' });
  chips.push({ stage: 'finish', key: 'studio.tve.plan.chip.export' });
  return chips;
}

export interface EnhanceStep { item: PlanItem; skipAudioEnhance: boolean }
/** group null = a single item's own export. */
export interface FinishStep { group: string | null; items: PlanItem[] }
export interface TveBuiltPlan { enhance: EnhanceStep[]; finish: FinishStep[]; idle: PlanItem[] }

/**
 * Full run: one FinishStep per distinct group (placed at the group's first item) plus one per ungrouped
 * planned item, keeping item order. Per-item run (`only`): a grouped item gets no FinishStep (its group's
 * export runs elsewhere), an ungrouped one gets its single FinishStep. Unknown `only` -> empty plan.
 */
export function buildPlan(state: TvePlanState, only?: string): TveBuiltPlan {
  const considered = only === undefined ? state.items : state.items.filter(i => i.key === only);
  if (only !== undefined && considered.length === 0) return { enhance: [], finish: [], idle: [] };
  const idle = considered.filter(i => !isPlanned(i, state));
  const planned = considered.filter(i => isPlanned(i, state));
  const enhance: EnhanceStep[] = planned
    .filter(i => i.enhance !== null)
    .map(i => ({ item: i, skipAudioEnhance: !i.audio }));
  const finish: FinishStep[] = [];
  if (only === undefined) {
    const seen = new Set<string>();
    for (const item of planned) {
      if (item.group !== null) {
        if (!seen.has(item.group)) {
          seen.add(item.group);
          finish.push({ group: item.group, items: planned.filter(i => i.group === item.group) });
        }
      } else {
        finish.push({ group: null, items: [item] });
      }
    }
  } else if (planned.length > 0 && planned[0].group === null) {
    finish.push({ group: null, items: [planned[0]] });
  }
  return { enhance, finish, idle };
}