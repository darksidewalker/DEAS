import { describe, expect, it } from 'vitest';
import { defaultTve, type TvePref } from '../features/studio/TvePostControls';
import {
  buildPlan, emptyPlan, enhanceChips, itemChips, isPlanned, planReducer,
  type PlanItem, type TvePlanState,
} from './tvePlan';

const pref = (patch: Partial<TvePref>): TvePref => ({ ...defaultTve, ...patch });
const item = (patch: Partial<PlanItem> & { key: string }): PlanItem => ({
  path: `/v/${patch.key}.mp4`, name: patch.key, cut: null, enhance: null, group: null, audio: true, exported: false, ...patch,
});
const state = (items: PlanItem[], extra?: Partial<TvePlanState>): TvePlanState =>
  ({ items, watermark: false, next: items.length, ...extra });

describe('planReducer', () => {
  it('add numbers keys from next and increments per item across two adds', () => {
    const a = planReducer(emptyPlan, { type: 'add', items: [{ path: '/a.mp4', name: 'a' }, { path: '/b.mp4', name: 'b' }] });
    expect(a.items.map(i => i.key)).toEqual(['p0', 'p1']);
    expect(a.next).toBe(2);
    expect(a.items[0]).toEqual({ key: 'p0', path: '/a.mp4', name: 'a', cut: null, enhance: null, group: null, audio: true, exported: false });
    const b = planReducer(a, { type: 'add', items: [{ path: '/c.mp4', name: 'c' }] });
    expect(b.items.map(i => i.key)).toEqual(['p0', 'p1', 'p2']);
    expect(b.next).toBe(3);
    expect(b.items[2].audio).toBe(true);
  });

  it('remove drops the item; an unknown key leaves the same object', () => {
    const s = state([item({ key: 'a' }), item({ key: 'b' })]);
    expect(planReducer(s, { type: 'remove', key: 'a' }).items.map(i => i.key)).toEqual(['b']);
    expect(planReducer(s, { type: 'remove', key: 'zz' })).toBe(s);
  });

  it('move shifts within bounds and clamps at both ends', () => {
    const s = state([item({ key: 'a' }), item({ key: 'b' }), item({ key: 'c' })]);
    expect(planReducer(s, { type: 'move', key: 'a', by: 2 }).items.map(i => i.key)).toEqual(['b', 'c', 'a']);
    expect(planReducer(s, { type: 'move', key: 'c', by: -2 }).items.map(i => i.key)).toEqual(['c', 'a', 'b']);
    expect(planReducer(s, { type: 'move', key: 'a', by: 100 })).toEqual({ ...s, items: ['b', 'c', 'a'].map(k => s.items.find(i => i.key === k)!) });
    expect(planReducer(s, { type: 'move', key: 'a', by: -5 })).toBe(s);
    expect(planReducer(s, { type: 'move', key: 'zz', by: 1 })).toBe(s);
  });

  it('cut stores a valid range, clears on null, and leaves invalid cuts as the same object', () => {
    const s = state([item({ key: 'a' })]);
    expect(planReducer(s, { type: 'cut', key: 'a', cut: { start: 1, end: 3 } }).items[0].cut).toEqual({ start: 1, end: 3 });
    const withCut = planReducer(s, { type: 'cut', key: 'a', cut: { start: 1, end: 3 } });
    expect(planReducer(withCut, { type: 'cut', key: 'a', cut: null }).items[0].cut).toBeNull();
    for (const bad of [
      { start: -1, end: 3 }, { start: 3, end: 3 }, { start: 3, end: 2 },
      { start: NaN, end: 3 }, { start: 0, end: Infinity }, { start: Infinity, end: 3 },
    ]) expect(planReducer(s, { type: 'cut', key: 'a', cut: bad })).toBe(s);
    expect(planReducer(s, { type: 'cut', key: 'zz', cut: { start: 0, end: 1 } })).toBe(s);
  });

  it('enhance stores and clears the preference; unknown key keeps the same object', () => {
    const s = state([item({ key: 'a' })]);
    const p = pref({ denoise: true });
    const withEnh = planReducer(s, { type: 'enhance', key: 'a', enhance: p });
    expect(withEnh.items[0].enhance).toBe(p);
    expect(planReducer(withEnh, { type: 'enhance', key: 'a', enhance: null }).items[0].enhance).toBeNull();
    expect(planReducer(s, { type: 'enhance', key: 'zz', enhance: p })).toBe(s);
  });

  it('group trims, maps "" to null, caps at 40 chars and clears on null', () => {
    const s = state([item({ key: 'a' })]);
    expect(planReducer(s, { type: 'group', key: 'a', group: '  A  ' }).items[0].group).toBe('A');
    expect(planReducer(s, { type: 'group', key: 'a', group: '' }).items[0].group).toBeNull();
    expect(planReducer(s, { type: 'group', key: 'a', group: 'x'.repeat(40) }).items[0].group).toBe('x'.repeat(40));
    expect(planReducer(s, { type: 'group', key: 'a', group: 'x'.repeat(41) })).toBe(s);
    const grouped = planReducer(s, { type: 'group', key: 'a', group: 'A' });
    expect(planReducer(grouped, { type: 'group', key: 'a', group: null }).items[0].group).toBeNull();
    expect(planReducer(s, { type: 'group', key: 'zz', group: 'A' })).toBe(s);
  });

  it('audio toggles the per-item sound flag', () => {
    const s = state([item({ key: 'a' })]);
    expect(planReducer(s, { type: 'audio', key: 'a', audio: false }).items[0].audio).toBe(false);
    expect(planReducer(s, { type: 'audio', key: 'zz', audio: false })).toBe(s);
  });

  it('watermark flips the global flag', () => {
    expect(planReducer(emptyPlan, { type: 'watermark', on: true }).watermark).toBe(true);
    expect(planReducer(state([], { watermark: true }), { type: 'watermark', on: false }).watermark).toBe(false);
  });

  it('removePaths drops matching paths and keeps the same object when nothing matches', () => {
    const s = state([item({ key: 'a', path: '/x/a.mp4' }), item({ key: 'b', path: '/x/b.mp4' })]);
    expect(planReducer(s, { type: 'removePaths', paths: ['/x/a.mp4'] }).items.map(i => i.key)).toEqual(['b']);
    expect(planReducer(s, { type: 'removePaths', paths: ['/nope'] })).toBe(s);
  });

  it('relocate rewrites path and name to the last segment of the new path', () => {
    const s = state([item({ key: 'a', path: '/old/a.mp4', name: 'a' }), item({ key: 'b', path: '/old/b.mp4' })]);
    const moved = planReducer(s, { type: 'relocate', from: '/old/a.mp4', to: '/new/dir/a.mp4' });
    expect(moved.items[0]).toEqual({ ...moved.items[0], path: '/new/dir/a.mp4', name: 'a.mp4' });
    expect(moved.items[1].path).toBe('/old/b.mp4');
    expect(planReducer(s, { type: 'relocate', from: '/old/a.mp4', to: 'C:\\videos\\a.mp4' }).items[0].name).toBe('a.mp4');
    expect(planReducer(s, { type: 'relocate', from: '/gone', to: '/new' })).toBe(s);
  });
});

describe('enhanceChips', () => {
  it('lists every enabled part in pipeline order and strips the model file name', () => {
    const all = pref({
      relayVsr: true, relayScale: 4, upscaleModel: 'models/upscale/4x_Foo.pth', rtxUpscale: true, rtxScale: 3,
      denoise: true, deblur: true, frameGen: true, engine: 'rife', multiplier: 4, loop: true,
    });
    expect(enhanceChips(all)).toStrictEqual([
      { stage: 'enhance', key: 'studio.tve.plan.chip.relay', values: { scale: 4 } },
      { stage: 'enhance', key: 'studio.tve.plan.chip.upscale', values: { model: '4x_Foo' } },
      { stage: 'enhance', key: 'studio.tve.plan.chip.rtxUpscale', values: { scale: 3 } },
      { stage: 'enhance', key: 'studio.tve.plan.chip.denoise' },
      { stage: 'enhance', key: 'studio.tve.plan.chip.deblur' },
      { stage: 'enhance', key: 'studio.tve.plan.chip.rife', values: { multiplier: 4 } },
      { stage: 'enhance', key: 'studio.tve.plan.chip.loop' },
    ]);
  });

  it('uses the frameGen key for the rtx engine and the rife key otherwise', () => {
    const rtx = pref({ frameGen: true, engine: 'rtx', multiplier: 2 });
    expect(enhanceChips(rtx)).toEqual([{ stage: 'enhance', key: 'studio.tve.plan.chip.frameGen', values: { multiplier: 2 } }]);
    const rife = pref({ frameGen: true, engine: 'rife', multiplier: 3 });
    expect(enhanceChips(rife)).toEqual([{ stage: 'enhance', key: 'studio.tve.plan.chip.rife', values: { multiplier: 3 } }]);
  });

  it('strips directory and extension on both path styles', () => {
    const win = pref({ upscaleModel: 'C:\\models\\bar.safetensors' });
    expect(enhanceChips(win)).toEqual([{ stage: 'enhance', key: 'studio.tve.plan.chip.upscale', values: { model: 'bar' } }]);
  });

  it('is empty for an all-off preference and carries no values key where there are none', () => {
    expect(enhanceChips(defaultTve)).toEqual([]);
    const chips = enhanceChips(pref({ denoise: true, loop: true }));
    expect(chips.map(c => c.key)).toEqual(['studio.tve.plan.chip.denoise', 'studio.tve.plan.chip.loop']);
    for (const chip of chips) expect(Object.keys(chip)).not.toContain('values');
  });
});

describe('itemChips and isPlanned', () => {
  it('summarises a planned grouped silenced trimmed item with watermark in exact order', () => {
    const a = item({ key: 'a', cut: { start: 0.5, end: 4.5 }, enhance: pref({ denoise: true }), group: 'A', audio: false });
    const b = item({ key: 'b', group: 'A' });
    const s = state([a, b], { watermark: true });
    expect(itemChips(a, s)).toStrictEqual([
      { stage: 'cut', key: 'studio.tve.plan.chip.trim', values: { start: '0.5', end: '4.5' } },
      { stage: 'enhance', key: 'studio.tve.plan.chip.denoise' },
      { stage: 'assemble', key: 'studio.tve.plan.chip.group', values: { group: 'A', size: 2 } },
      { stage: 'finish', key: 'studio.tve.plan.chip.silence' },
      { stage: 'finish', key: 'studio.tve.plan.chip.watermark' },
      { stage: 'finish', key: 'studio.tve.plan.chip.export' },
    ]);
  });

  it('returns [] for an unplanned item; the global watermark plans every item', () => {
    const plain = item({ key: 'a' });
    expect(itemChips(plain, state([plain]))).toEqual([]);
    expect(itemChips(plain, state([plain], { watermark: true }))).toEqual([
      { stage: 'finish', key: 'studio.tve.plan.chip.watermark' },
      { stage: 'finish', key: 'studio.tve.plan.chip.export' },
    ]);
    expect(isPlanned(plain, state([plain]))).toBe(false);
    expect(isPlanned(plain, state([plain], { watermark: true }))).toBe(true);
  });

  it('omits silence and watermark chips when the item is planned only by its enhance stage', () => {
    const a = item({ key: 'a', enhance: pref({ deblur: true }) });
    const s = state([a]);
    expect(itemChips(a, s)).toEqual([
      { stage: 'enhance', key: 'studio.tve.plan.chip.deblur' },
      { stage: 'finish', key: 'studio.tve.plan.chip.export' },
    ]);
  });
});

describe('buildPlan', () => {
  const a = item({ key: 'a', group: 'A', enhance: pref({ denoise: true }) });
  const b = item({ key: 'b', enhance: pref({ deblur: true }) });
  const c = item({ key: 'c', group: 'A' });
  const d = item({ key: 'd' });
  const s = state([a, b, c, d]);

  it('full run: groups around an ungrouped item export in first-occurrence order, idle items get no steps', () => {
    const plan = buildPlan(s);
    expect(plan.idle).toEqual([d]);
    expect(plan.enhance).toEqual([{ item: a, skipAudioEnhance: false }, { item: b, skipAudioEnhance: false }]);
    expect(plan.finish).toEqual([
      { group: 'A', items: [a, c] },
      { group: null, items: [b] },
    ]);
  });

  it('a silenced item skips audio enhancement but still runs its enhance stage', () => {
    const quiet = item({ key: 'q', enhance: pref({ loop: true }), audio: false });
    const plan = buildPlan(state([quiet]));
    expect(plan.enhance).toEqual([{ item: quiet, skipAudioEnhance: true }]);
    expect(plan.finish).toEqual([{ group: null, items: [quiet] }]);
  });

  it('per-item run of a grouped item enhances only and never triggers the group export', () => {
    const plan = buildPlan(s, 'a');
    expect(plan.enhance).toEqual([{ item: a, skipAudioEnhance: false }]);
    expect(plan.finish).toEqual([]);
    expect(plan.idle).toEqual([]);
  });

  it('per-item run of an ungrouped planned item gives it its own export step', () => {
    const plan = buildPlan(s, 'b');
    expect(plan.enhance).toEqual([{ item: b, skipAudioEnhance: false }]);
    expect(plan.finish).toEqual([{ group: null, items: [b] }]);
    expect(plan.idle).toEqual([]);
  });

  it('per-item run of an unplanned item leaves everything empty except idle', () => {
    const plan = buildPlan(s, 'd');
    expect(plan.enhance).toEqual([]);
    expect(plan.finish).toEqual([]);
    expect(plan.idle).toEqual([d]);
  });

  it('an unknown only key yields an empty plan', () => {
    expect(buildPlan(s, 'zz')).toEqual({ enhance: [], finish: [], idle: [] });
  });
});

describe('explicit export (P-09b2b)', () => {
  it('an item added for export is planned with only the export chip, and the flag can be turned off', () => {
    let s = planReducer(emptyPlan, { type: 'add', items: [{ path: '/a.mp4', name: 'a', exported: true }] });
    const [a] = s.items;
    expect(a.exported).toBe(true);
    expect(isPlanned(a, s)).toBe(true);
    expect(itemChips(a, s)).toEqual([{ stage: 'finish', key: 'studio.tve.plan.chip.export' }]);
    expect(buildPlan(s).finish).toEqual([{ group: null, items: [a] }]);
    s = planReducer(s, { type: 'exported', key: 'p0', exported: false });
    expect(isPlanned(s.items[0], s)).toBe(false);
    expect(planReducer(s, { type: 'exported', key: 'nope', exported: true })).toBe(s);
  });
});
