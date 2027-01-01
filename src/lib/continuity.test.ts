import { describe, expect, it } from 'vitest';
import { isContinuityPlan, nextStep, resolveClip, withProtection, type ContinuityPlan, type ModeFamily } from './continuity';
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
  it('is part of a saved plan', () => {
    expect([isContinuityPlan(plan), isContinuityPlan({ ...plan, protect: 'yes' })]).toEqual([true, false]);
  });
});
