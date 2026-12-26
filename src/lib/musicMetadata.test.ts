import { describe, expect, it } from 'vitest';
import cases from '../../tests/fixtures/music/graphs.json' with { type: 'json' };
import { musicFromMetadata } from './musicMetadata';
import type { ImageMetadata } from './imageMetadata';

type Graph = Record<string, { class_type: string; inputs: Record<string, unknown> }>;
const all = cases as unknown as Record<string, { intent: Record<string, unknown>; graph: Graph }>;
const saved = (graph: unknown): ImageMetadata => [['prompt', JSON.stringify(graph)]];

describe('a song\'s settings from its file', () => {
  // The same graphs are compared with what the native compiler writes (`jobs_music_tests.rs`).
  it.each(Object.keys(all))('come back exactly: %s', name => {
    const { graph } = all[name];
    // The native JSON reader may turn the last digit of a length.
    const written = Object.values(graph).find(n => /LatentAudio$/.test(n.class_type))!.inputs.seconds, intent = typeof written === 'number' ? { ...all[name].intent, maxDuration: written } : all[name].intent;
    expect(Math.abs((intent.maxDuration as number) - (all[name].intent.maxDuration as number))).toBeLessThan(1e-9);
    expect(musicFromMetadata(saved(graph), () => intent.family as string)).toEqual(intent);
    // Without the model the file name tells the variant.
    expect(musicFromMetadata(saved(graph))).toEqual(intent);
  });
  it('does not take an installed model of another kind for the family', () => {
    expect(musicFromMetadata(saved(all['ace-1.5-turbo'].graph), () => 'yue2')!.family).toBe('ace-step-1-5-turbo');
  });
  it('is null for anything else', () => {
    expect(musicFromMetadata([])).toBeNull();
    expect(musicFromMetadata([['prompt', 'a cat']])).toBeNull();
    expect(musicFromMetadata(saved({ 1: { class_type: 'KSampler', inputs: {} } }))).toBeNull();
    const change = (edit: (g: Graph) => void) => { const g = structuredClone(all['ace-1.5-xl-split-loras'].graph); edit(g); return musicFromMetadata(saved(g)); };
    expect(change(g => { g.M.inputs.tags = ['X', 0]; })).toBeNull(); // the style is made by another node
    expect(change(g => { g.S2 = structuredClone(g.S); })).toBeNull(); // two samplers
    expect(change(g => { g.AL1.inputs.model = ['AL2', 0]; })).toBeNull(); // a loop
    expect(change(g => { delete g.L; })).toBeNull();
  });
});
