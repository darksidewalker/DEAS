import { describe, expect, test } from 'vitest';
import { chainExports, defaultPlan, isContinuityPlan, isLtxClipFrames, newStep, nextLtxStep, pinStep } from './continuity';
import { isLtxOverlapFrames, ltxOverlapFrames } from './videoIntent';

describe('LTX continuity plan', () => {
  test('overlaps and clip lengths are 8k+1', () => {
    expect(ltxOverlapFrames.every(n => isLtxOverlapFrames(n) && (n - 1) % 8 === 0)).toBe(true);
    expect([22, 24, 8, 81].some(isLtxOverlapFrames)).toBe(false);
    expect([9, 73, 97, 145].every(isLtxClipFrames)).toBe(true);
    expect([5, 8, 96, 4.5].some(isLtxClipFrames)).toBe(false);
  });
  test('the plan keeps both grids apart and accepts an 8k+1 source length', () => {
    const plan = { ...defaultPlan(), overlapFrames: 22 as const, ltxOverlapFrames: 33 as const, source: { clipId: 'clip_1', endpoint: 'http://127.0.0.1:1', frames: 97 } };
    expect(isContinuityPlan(plan)).toBe(true);
    expect(isContinuityPlan({ ...plan, ltxOverlapFrames: 22 })).toBe(false);
    expect(isContinuityPlan({ ...plan, source: { ...plan.source, frames: 98 } })).toBe(false);
  });
  test('steps emit the ltx block: a take captures, a continuation pins its source and overlap', () => {
    const one = { ...newStep(4) }, two = { ...newStep(3) };
    let plan = { ...defaultPlan(), session: 'ltx-a', steps: [one, two] };
    expect(nextLtxStep(plan)).toEqual({ index: 0, continuity: { session: 'ltx-a', sourceId: '', capture: true } });
    plan = pinStep(plan, 0, 'clip_1', 'job1');
    expect(nextLtxStep(plan)).toEqual({ index: 1, continuity: { session: 'ltx-a', sourceId: 'clip_1', capture: true, overlapFrames: 25 } });
    plan = { ...plan, ltxOverlapFrames: 41 };
    expect(nextLtxStep(plan)?.continuity.overlapFrames).toBe(41);
    expect(nextLtxStep(pinStep(plan, 1, 'clip_2', 'job2'))).toBeNull();
    expect(nextLtxStep({ ...plan, source: { clipId: 'a'.repeat(64), endpoint: 'http://x', kind: 'video' } })).toBeNull();
  });
  test('the files of a chain: the last whole timeline, then every later segment, or nothing when a part is missing', () => {
    const clip = (clipId: string, frames: number, file: { startFrame?: number; frames?: number; type?: string } | null) =>
      ({ clipId, parent: null, frames, completed: 1, export: file && { filename: `${clipId}.mp4`, subfolder: '', type: 'output', ...file } });
    const names = (...chain: Parameters<typeof chainExports>[0]) => chainExports(chain)?.map(f => f.filename);
    const take = clip('a', 73, { startFrame: 0, frames: 73 }), b = clip('b', 145, { startFrame: 73, frames: 72 }), c = clip('c', 193, { startFrame: 145, frames: 48 });
    expect(names(take, b, c)).toEqual(['a.mp4', 'b.mp4', 'c.mp4']);
    expect(names(take, clip('b', 145, { startFrame: 0, frames: 145 }), c)).toEqual(['b.mp4', 'c.mp4']);
    expect(names(take, b, clip('c', 193, {}))).toEqual(['c.mp4']); // an older listing without the frame range: the whole timeline
    expect(names(take, clip('b', 145, null), c)).toBeUndefined();
    expect(names(take, clip('b', 145, { startFrame: 73, frames: 72, type: 'temp' }))).toBeUndefined();
    expect(names(take, clip('b', 145, null), clip('c', 193, { startFrame: 0, frames: 193 }))).toEqual(['c.mp4']);
    expect(names(b, c)).toBeUndefined();
  });
});
