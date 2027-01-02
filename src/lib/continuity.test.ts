import { describe, expect, it } from 'vitest';
import { chainSeed, isContinuityPlan, nextStep, resolveClip, withProtection, type ContinuityPlan, type ModeFamily } from './continuity';
import type { H3Clip, H3ImportedVideo } from './jobs';

/** A session clip made from the plan's pinned imported video, and the first clip continued from it. */
const parentClip = (family?: ModeFamily): H3Clip => ({
  clipId: 'src', parent: null, frames: 121, completed: 10, export: null,
  ...(family ? { importedVideo: { sourceId: 'src1', width: 512, height: 512, modeFamily: family } }
    : { importedVideo: { sourceId: 'src1', width: 512, height: 512 } as unknown as H3ImportedVideo }),
});
const chainClip: H3Clip = { clipId: 'c1', parent: 'src', frames: 121, completed: 20, export: null };
const imported = (family?: ModeFamily): H3ImportedVideo =>
  family ? { sourceId: 'src1', width: 512, height: 512, modeFamily: family }
    : { sourceId: 'src1', width: 512, height: 512 } as unknown as H3ImportedVideo;

describe('resolveClip and the latent family of a continued chain', () => {
  it('finds the clip continued from the pinned source', () => {
    expect(resolveClip([chainClip, parentClip('ref2va')], undefined, imported('ref2va'))).toBe('c1');
  });

  it('refuses a source clip from a different latent family', () => {
    expect(resolveClip([chainClip, parentClip('fl2va')], undefined, imported('ref2va'))).toBeUndefined();
  });

  // A session listing or a saved plan from before `mode_family` was recorded stays compatible: an unknown
  // family matches instead of resolving nothing and leaving the step without its clip.
  it('still resolves when either side records no family', () => {
    expect(resolveClip([chainClip, parentClip()], undefined, imported('ref2va'))).toBe('c1');
    expect(resolveClip([chainClip, parentClip('ref2va')], undefined, imported())).toBe('c1');
    expect(resolveClip([chainClip, parentClip()], undefined, imported())).toBe('c1');
  });
});

it('counts a fixed seed on from clip to clip', () => {
  expect([0, 1, 5].map(i => chainSeed(4711, i))).toEqual([4711, 4712, 4716]);
  expect(Number.isSafeInteger(chainSeed(Number.MAX_SAFE_INTEGER, 3))).toBe(true);
});
describe('holding the first picture of a chain', () => {
  const plan: ContinuityPlan = { enabled: true, session: 's', outputMode: 'segment', protect: true, overlapFrames: 39, steps: [{ id: 'a', seconds: 5, action: '', clipId: 'c1' }, { id: 'b', seconds: 5, action: 'x' }] };
  it('goes with every continued clip, never with the first take or an imported video', () => {
    expect(nextStep(plan)!.continuity).toMatchObject({ sourceId: 'c1', overlapFrames: 39, degradationProtection: { enabled: true } });
    expect(nextStep({ ...plan, steps: [{ id: 'a', seconds: 5, action: '' }] })!.continuity).not.toHaveProperty('degradationProtection');
    const video = { clipId: 'a'.repeat(64), endpoint: 'http://b', kind: 'video' as const };
    expect(nextStep({ ...plan, source: video, steps: [{ id: 'a', seconds: 5, action: 'x' }] })!.continuity).not.toHaveProperty('degradationProtection');
    expect(nextStep({ ...plan, source: video })!.continuity).toHaveProperty('degradationProtection');
    expect(nextStep(withProtection(plan, false))!.continuity).not.toHaveProperty('degradationProtection');
  });
  it('runs free through a change of pose and holds the new pose after it', () => {
    const chain = (moves: number[], made: number) => nextStep({ ...plan, steps: Array.from({ length: 8 }, (_, i) => ({ id: `s${i}`, seconds: 5, action: 'x', ...(i < made ? { clipId: `c${i}` } : {}), ...(moves.includes(i) ? { pose: true as const } : {}) })) })!.continuity.degradationProtection;
    // She kneels in clip 2: that one and the next are free, the next is held from then on.
    expect([1, 2, 3, 4, 7].map(n => chain([2], n))).toEqual([{ enabled: true }, undefined, undefined, { enabled: true, anchorId: 'c3' }, { enabled: true, anchorId: 'c3' }]);
    // A movement over two clips, and a second one later.
    expect([3, 4, 5].map(n => chain([2, 3], n))).toEqual([undefined, undefined, { enabled: true, anchorId: 'c4' }]);
    expect([5, 6, 7].map(n => chain([2, 5], n))).toEqual([undefined, undefined, { enabled: true, anchorId: 'c6' }]);
  });
  it('is part of a saved plan', () => {
    expect([isContinuityPlan({ ...plan, steps: [{ ...plan.steps[0], pose: true }] }), isContinuityPlan({ ...plan, steps: [{ ...plan.steps[0], pose: 'x' }] })]).toEqual([true, false]);
    expect([isContinuityPlan(plan), isContinuityPlan({ ...plan, protect: 'yes' })]).toEqual([true, false]);
  });
});
