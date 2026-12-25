import { expect, test } from 'vitest';
import { compileRecipe, type DiagnosticImageIntentV1 } from './execution';
import { generationSettings } from './imageMetadata';
import { activeRegions, fitRegion, fromRegions, isRegionRows, nextRegion, regionBetween, regionGate, regionNodes, regionSpecs, regionsWithoutPrompt, type RegionRow } from './regions';

const row = (over: Partial<RegionRow> = {}): RegionRow => ({ on: true, prompt: 'a red fox', weight: 2, x: 0, y: 0, width: 0.5, height: 1, ...over });
const intent = { recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, positivePrompt: 'a forest', negativePrompt: 'text', checkpoint: 'm.safetensors', seed: 1, width: 1008, height: 752, steps: 20, cfg: 5, sampler: 'euler', scheduler: 'normal', outputPrefix: 'DEAS_test' } satisfies DiagnosticImageIntentV1;
const allow = { nodes: ['CheckpointLoaderSimple', 'UNETLoader', 'CLIPLoader', 'VAELoader', 'CLIPTextEncode', 'EmptyLatentImage', 'KSampler', 'VAEDecode', 'SaveImage', 'LoadImageMask', 'ConditioningSetMask', ...regionNodes(false), ...regionNodes(true)], checkpoints: ['m.safetensors'], diffusionModels: ['m.safetensors'], textEncoders: ['c.safetensors'], clipTypes: ['krea2'], vaes: ['v.safetensors'], samplers: ['euler'], schedulers: ['normal'] };
const krea = { ...intent, family: 'krea-2', diffusion: { textEncoder: 'c.safetensors', clipType: 'krea2', vae: 'v.safetensors', family: 'krea-2' } };
const restored = (graph: object) => generationSettings([['prompt', JSON.stringify(graph)]]);

test('geometry stays inside the canvas and above the smallest edge', () => {
  expect(regionBetween({ x: 0.812, y: 0.9 }, { x: 0.203, y: -3 })).toMatchObject({ x: 0.2, y: 0, width: 0.61, height: 0.9 });
  expect(regionBetween({ x: 0.99, y: 0.99 }, { x: 1.4, y: 1 })).toMatchObject({ width: 0.05, height: 0.05, x: 0.95, y: 0.95 });
  // Moving out of the canvas stops at the edge and keeps the size.
  expect(fitRegion(row({ x: 0.9, y: -0.2, width: 0.3, height: 0.4 }))).toMatchObject({ x: 0.7, y: 0, width: 0.3, height: 0.4 });
  for (let n = 0; n < 500; n++) {
    const at = () => ({ x: (n * 0.6180339) % 1.3 - 0.1, y: (n * 0.7548776) % 1.3 - 0.1 });
    expect(isRegionRows([fitRegion(row({ ...at(), width: (n * 0.3247) % 1.2, height: (n * 0.1123) % 1.2 }))])).toBe(true);
  }
});
test('the add button lays out halves first, then a centred box', () => {
  const a = nextRegion([]), b = nextRegion([a]), c = nextRegion([a, b]);
  expect([a, b, c].map(r => [r.x, r.y, r.width, r.height])).toEqual([[0, 0, 0.5, 1], [0.5, 0, 0.5, 1], [0.25, 0.25, 0.5, 0.5]]);
  expect(a).toMatchObject({ on: true, prompt: '', weight: 2 });
});
test('only rows that are on with a strength are sent; one without a prompt is named', () => {
  const rows = [row(), row({ on: false }), row({ weight: 0 }), row({ prompt: '  ' })];
  expect(activeRegions(rows)).toHaveLength(2);
  expect(regionsWithoutPrompt(rows)).toEqual([4]);
  expect(regionSpecs([rows[0]])).toEqual([{ area: { x: 0, y: 0, width: 0.5, height: 1 }, prompt: 'a red fox', weight: 2 }]);
});
test('stored rows are checked: count, range, bounds and shape', () => {
  expect(isRegionRows([row()])).toBe(true);
  for (const bad of [Array(9).fill(row()), [row({ x: 0.6 })], [row({ weight: 11 })], [row({ width: 0 })], [{ ...row(), mask: 'x' }], [row({ prompt: 'a\u0000' })], {}, null]) expect(isRegionRows(bad)).toBe(false);
});
test('the gate names why a job cannot take regions', () => {
  const sdxl = { id: 'sdxl' }, all = [...regionNodes(false), ...regionNodes(true)];
  expect(regionGate({ family: sdxl, editing: false, nodes: all })).toBe('');
  expect(regionGate({ family: sdxl, editing: false })).toBe('');
  expect(regionGate({ family: undefined, editing: false, nodes: all })).toBe('');
  expect(regionGate({ family: sdxl, editing: true, nodes: all })).toBe('mode');
  for (const family of [{ id: 'minimax-h3' }, { id: 'mage', encodeNode: 'TextEncodeMageFlowEdit' }, { id: 'minimax-h3-image', condNode: {} }]) expect(regionGate({ family, editing: false, nodes: all })).toBe('family');
  // Each arm needs only its own nodes.
  expect(regionGate({ family: sdxl, editing: false, nodes: regionNodes(false) })).toBe('');
  expect(regionGate({ family: { id: 'krea-2', temporalLatent: true }, editing: false, nodes: regionNodes(false) })).toBe('nodeMissing');
});
test('a saved picture gives its boxes and the main prompt back, from an area graph and from a mask graph', () => {
  const rows = [row({ x: 0.03, y: 0.11, width: 0.47, height: 0.6 }), row({ prompt: 'a blue owl', weight: 1.5, x: 0.5, y: 0.25, width: 0.5, height: 0.75 })];
  const area = restored(compileRecipe({ ...intent, regions: regionSpecs(rows) }, allow).graph)!;
  expect(area).toMatchObject({ positive: 'a forest', negative: 'text', regions: rows });
  expect(area.skipped).toBeUndefined();
  const video = JSON.parse(JSON.stringify(compileRecipe({ ...krea, regions: regionSpecs(rows) }, allow).graph));
  expect(video.RG0.class_type).toBe('ConditioningSetAreaPercentageVideo');
  expect(restored(video)).toMatchObject({ positive: 'a forest', textEncoder: 'c.safetensors', regions: rows });
  // Krea 2 and Anima pictures of 0.4.32 and 0.4.33 hold the box as a drawn mask, in whole pixels.
  rows.forEach((r, i) => {
    const px = (v: number, edge: number) => Math.round(v * edge);
    video[`RB${i}`] = { class_type: 'SolidMask', inputs: { value: 0, width: 1008, height: 752 } };
    video[`RW${i}`] = { class_type: 'SolidMask', inputs: { value: 1, width: px(r.x + r.width, 1008) - px(r.x, 1008), height: px(r.y + r.height, 752) - px(r.y, 752) } };
    video[`RM${i}`] = { class_type: 'MaskComposite', inputs: { destination: [`RB${i}`, 0], source: [`RW${i}`, 0], x: px(r.x, 1008), y: px(r.y, 752), operation: 'add' } };
    video[`RG${i}`] = { class_type: 'ConditioningSetMask', inputs: { conditioning: [`RX${i}`, 0], mask: [`RM${i}`, 0], strength: r.weight, set_cond_area: 'default' } };
  });
  const drawn = restored(video)!;
  expect(isRegionRows(drawn.regions)).toBe(true);
  drawn.regions!.forEach((r, i) => {
    expect([r.prompt, r.weight, r.on]).toEqual([rows[i].prompt, rows[i].weight, true]);
    for (const [k, edge] of [['x', 1008], ['width', 1008], ['y', 752], ['height', 752]] as const) expect(Math.abs(r[k] - rows[i][k]) * edge).toBeLessThan(1.1);
  });
  expect(restored(compileRecipe(intent, allow).graph)!.regions).toBeUndefined();
});
test('a painted mask cannot come back as a box and is reported; a foreign combine stays unread', () => {
  const mask = 'deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png';
  const mixed = [{ mask, prompt: 'x' }, ...regionSpecs([row()])];
  const found = restored(compileRecipe({ ...intent, regions: mixed }, allow).graph)!;
  expect(found.regions).toEqual([row()]);
  expect(found.skipped).toEqual(['regions']);
  expect(found.positive).toBe('a forest');
  expect(fromRegions(mixed)).toEqual({ rows: [row()], dropped: 1 });
  const foreign = JSON.parse(JSON.stringify(compileRecipe({ ...intent, regions: regionSpecs([row()]) }, allow).graph));
  foreign.RY0.inputs.conditioning_2 = ['RX0', 0];
  expect(restored(foreign)).toMatchObject({ negative: 'text' });
  expect(restored(foreign)!.positive).toBeUndefined();
  expect(restored(foreign)!.skipped).toBeUndefined();
});
