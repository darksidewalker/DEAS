import test from 'node:test';
import assert from 'node:assert/strict';
import { cellSignature, expandRange, gridKindsFor, planGrid, runOrder, splitValues, gridFolderName, type GridBase, type GridLine } from '../src/lib/grid.ts';
import { buildManifest, cellAt, cellFileName, compareAxes, compareCell, exportedManifest, gridCellWidth, gridHtml, gridImageLayout, gridPages, shareSafeManifest, videoJobs, type GridCellResult, type GridManifest } from '../src/lib/gridExport.ts';
import { parseSavedGrid } from '../src/lib/gridSaved.ts';

const h3 = { name: 'MiniMaxH3/h3_turbo.safetensors', path: '/m/h3', family: 'minimax-h3' };
const h3b = { name: 'MiniMaxH3/h3_base.safetensors', path: '/m/h3b', family: 'minimax-h3' };
const krea = { name: 'krea2.safetensors', path: '/m/krea', family: 'krea-2' };
const base: GridBase = {
  pipeline: 't2i', media: 'image', model: h3, models: [h3, h3b, krea],
  positive: 'a red car in the rain', negative: 'blurry', seed: 42, wildcardSeed: 7,
  steps: 8, cfg: 1, sampler: 'euler', scheduler: 'simple', width: 1024, height: 768,
  loras: [{ name: 'MiniMaxH3/turbo.safetensors', strength: 1 }],
  samplers: ['euler', 'er_sde', 'res_multistep'], schedulers: ['simple', 'beta'],
  loraNames: ['MiniMaxH3/turbo.safetensors', 'MiniMaxH3/style.safetensors', 'krea/detail.safetensors'],
};
const line = (kind: GridLine['kind'], values: string, find?: string, n = 0): GridLine => ({ id: `l${n}`, kind, values, ...(find !== undefined ? { find } : {}) });

test('Swarm value syntax: commas, `||` when values hold commas, numeric ranges with an optional step', () => {
  assert.deepEqual(splitValues('a, b ,,c'), ['a', 'b', 'c']);
  assert.deepEqual(splitValues('red, glossy || blue, matte'), ['red, glossy', 'blue, matte']);
  assert.deepEqual(expandRange('4..8'), [4, 5, 6, 7, 8]);
  assert.deepEqual(expandRange('1..2..0.5'), [1, 1.5, 2]);
  assert.deepEqual(expandRange('3..1'), [3, 2, 1]);
  assert.equal(expandRange('euler'), undefined);
});

test('a grid is the Cartesian product of its lines; X varies fastest, the seed is pinned and SKIP cells stay in place', () => {
  const plan = planGrid(base, [line('steps', '4..6'), line('sampler', 'euler, SKIP:er_sde', undefined, 1)]);
  assert.equal(plan.cells.length, 6);
  assert.deepEqual(plan.cells.map(c => c.key), ['0-0', '1-0', '2-0', '0-1', '1-1', '2-1']);
  assert.deepEqual([plan.runnable, plan.skipped, plan.invalid], [3, 3, 0]);
  assert.deepEqual(plan.cells[1].handoff, { model: h3, loras: base.loras, positive: base.positive, negative: base.negative, seed: 42, wildcardSeed: 7, steps: 5, sampler: 'euler' });
  assert.deepEqual(plan.cells[4].labels, ['5', 'SKIP:er_sde'.slice(5)]);
});

test('values are checked against what Generate offers: models of this pipeline, installed LoRAs, backend samplers, the model\'s pixel multiple', () => {
  const plan = planGrid(base, [line('model', 'h3_base, unknown_model'), line('sampler', 'euler, dpmpp_9m', undefined, 1)]);
  assert.equal(plan.cells[0].error, undefined);
  assert.deepEqual([plan.cells[1].error, plan.cells[1].param], ['grid.value.model', 'unknown_model']);
  assert.deepEqual([plan.cells[2].error, plan.cells[2].param], ['grid.value.sampler', 'dpmpp_9m']);
  // A size off the model's grid is saved exactly; only odd edges are refused.
  const sizes = planGrid(base, [line('size', '1024x768, 1920x1080, 1001x768')]);
  assert.deepEqual(sizes.cells.map(c => c.error), [undefined, undefined, 'grid.value.even']);
  assert.equal(sizes.cells[0].handoff.exact, undefined);
  assert.deepEqual([sizes.cells[1].handoff.width, sizes.cells[1].handoff.height, sizes.cells[1].handoff.exact], [1920, 1080, true]);
  assert.equal(planGrid(base, [line('lora', 'missing:0.5')]).cells[0].error, 'grid.value.lora');
});

test('LoRA values add to the base LoRAs (the same file takes the new strength); a model of another family starts without them', () => {
  const plan = planGrid(base, [line('lora', 'none || style:0.6 + turbo:0.5'), line('model', 'h3_turbo, krea2', undefined, 1)]);
  assert.deepEqual(plan.cells[0].handoff.loras, [{ name: 'MiniMaxH3/turbo.safetensors', strength: 1 }]);
  assert.deepEqual(plan.cells[1].handoff.loras, [{ name: 'MiniMaxH3/turbo.safetensors', strength: 0.5 }, { name: 'MiniMaxH3/style.safetensors', strength: 0.6 }]);
  assert.deepEqual(plan.cells[2].handoff.loras, []);
  assert.equal(plan.cells[1].labels[0], 'style:0.6 + turbo:0.5');
});

test('prompt replace needs its find text in the prompt and replaces every occurrence; wildcard tokens work as find text', () => {
  const plan = planGrid({ ...base, positive: 'a __color__ car, __color__ rims' }, [line('prompt', 'red || deep blue, glossy', '__color__')]);
  assert.deepEqual(plan.cells.map(c => c.handoff.positive), ['a red car, red rims', 'a deep blue, glossy car, deep blue, glossy rims']);
  assert.equal(planGrid(base, [line('prompt', 'x', 'truck')]).cells[0].error, 'grid.line.findMissing');
  assert.equal(planGrid(base, [line('prompt', 'x', '')]).cells[0].error, 'grid.line.find');
});

test('execution runs one model\'s cells together; cell coordinates never change', () => {
  const plan = planGrid(base, [line('steps', '4, 8'), line('model', 'h3_turbo, krea2', undefined, 1)]);
  assert.deepEqual(runOrder(plan).map(c => c.key), ['0-0', '1-0', '0-1', '1-1']);
  const byModelX = planGrid(base, [line('model', 'h3_turbo, krea2'), line('steps', '4, 8', undefined, 1)]);
  assert.deepEqual(runOrder(byModelX).map(c => c.key), ['0-0', '0-1', '1-0', '1-1']);
});

test('caps: no model or no grid support stops the plan; more than the hard cap is refused', () => {
  assert.equal(planGrid({ ...base, model: null }, [line('steps', '4')]).error, 'grid.noModel');
  assert.equal(planGrid({ ...base, media: null }, [line('steps', '4')]).error, 'grid.noMedia');
  assert.equal(planGrid(base, [line('seed', '0..99'), line('steps', '1..11', undefined, 1)]).error, 'grid.tooManyCells');
  assert.deepEqual(gridKindsFor({ media: 'video', pipeline: 't2v' }).includes('seconds'), true);
  assert.deepEqual(gridKindsFor({ media: 'image', pipeline: 't2i' }).includes('denoise'), false);
  assert.equal(gridFolderName('My grid: steps/cfg?'), 'My-grid-steps-cfg');
});

test('export: manifest with relative cell files, pages beyond X/Y, image layout and an HTML viewer that cannot be broken by prompts', () => {
  const plan = planGrid(base, [line('steps', '4, 8'), line('cfg', '1, 2', undefined, 1), line('seed', '1, 2', undefined, 2)]);
  const results = new Map<string, GridCellResult>([['1-0-1', { key: '1-0-1', coords: [1, 0, 1], labels: ['8', '1', '2'], state: 'done', file: '/out/job/a_00001_.PNG' }]]);
  const m = buildManifest('Test', base, plan, results, '2026-12-01T00:00:00Z');
  assert.equal(m.cells.length, 8);
  assert.equal(m.cells.find(c => c.key === '0-0-0')?.state, 'pending');
  assert.equal(exportedManifest(m).cells.find(c => c.key === '1-0-1')?.file, 'cells/c1-0-1.png');
  assert.equal(cellFileName('0-1', '/x/y.mp4'), 'cells/c0-1.mp4');
  assert.deepEqual(gridPages(m), [[0], [1]]);
  assert.equal(cellAt(m, 1, 0, [1])?.state, 'done');
  const layout = gridImageLayout(m, 4 / 3, 300);
  assert.deepEqual([layout.width, layout.height, layout.cell.height], [200 + 2 * 300, 96 + 2 * 225, 225]);
  const html = gridHtml({ ...m, base: { ...m.base, positive: '</script><img src=x onerror=alert(1)>' } }, { xAxis: 'X' });
  assert.ok(html.includes('<script id="grid-data" type="application/json">'));
  assert.equal(html.split('</script>').length - 1, 2);
});

const done = (plan: ReturnType<typeof planGrid>, keys?: string[]) => new Map<string, GridCellResult>(plan.cells.filter(c => !keys || keys.includes(c.key)).map(c => [c.key, { key: c.key, coords: c.coords, labels: c.labels, state: 'done', file: `/out/${c.key}.mp4`, settings: { model: 'm', positive: 'secret prompt', negative: '', seed: 1, steps: 8, cfg: 1, sampler: 'euler', scheduler: 'simple', width: 1, height: 1, loras: [] }, signature: 'sig' }]));

test('preset lines pick saved Generate presets by name and carry their overrides in the cell', () => {
  const presets = [{ name: 'Cinematic', settings: { 'studio.run.cfg': 3 } }, { name: 'Fast', settings: { 'studio.run.steps': 4 } }];
  const plan = planGrid({ ...base, presets }, [line('preset', 'cinematic || Fast || nope')]);
  assert.deepEqual(plan.cells.map(c => c.handoff.preset?.name), ['Cinematic', 'Fast', undefined]);
  assert.deepEqual([plan.cells[2].error, plan.cells[2].param], ['grid.value.preset', 'nope']);
  assert.ok(gridKindsFor({ media: 'image', pipeline: 't2i' }).includes('preset'));
});

test('cell signatures change with the cell and with the draft values the grid sees, not with the cell key', () => {
  const a = planGrid(base, [line('steps', '4, 8')]), b = planGrid(base, [line('steps', '8, 4')]);
  assert.equal(cellSignature(base, a.cells[1]), cellSignature(base, b.cells[0]));
  assert.notEqual(cellSignature(base, a.cells[0]), cellSignature(base, a.cells[1]));
  assert.notEqual(cellSignature(base, a.cells[0]), cellSignature({ ...base, cfg: 2 }, a.cells[0]));
  // The same canvas saved at 1080 lines is another file; grids from before the exact size keep their signature.
  assert.notEqual(cellSignature(base, a.cells[0]), cellSignature({ ...base, exactSize: { width: 1920, height: 1080 } }, a.cells[0]));
  assert.ok(!cellSignature(base, a.cells[0]).includes('exactSize'));
});

test('comparison videos: at most 16 places each, whole rows when X fits, 4x4 tiles otherwise, empty places kept, pages numbered', () => {
  const vbase = { ...base, media: 'video' as const, pipeline: 't2v' };
  const small = planGrid(vbase, [line('steps', '1..3'), line('cfg', '1, 2', undefined, 1)]);
  const m1 = exportedManifest(buildManifest('v', vbase, small, done(small, ['0-0', '1-0', '2-1']), 'now'));
  const j1 = videoJobs(m1);
  assert.deepEqual(j1.map(j => [j.output, j.columns, j.rows]), [['grid-video-1.mp4', 3, 2]]);
  assert.deepEqual(j1[0].cells.map(c => c?.file ?? null), ['cells/c0-0.mp4', 'cells/c1-0.mp4', null, null, null, 'cells/c2-1.mp4']);
  const tall = planGrid(vbase, [line('steps', '1..5'), line('cfg', '1..5', undefined, 1), line('seed', '1, 2', undefined, 2)]);
  const j2 = videoJobs(exportedManifest(buildManifest('v', vbase, tall, done(tall), 'now')));
  assert.deepEqual(j2.map(j => [j.output, j.columns, j.rows]), [['grid-video-1-1.mp4', 5, 3], ['grid-video-1-2.mp4', 5, 2], ['grid-video-2-1.mp4', 5, 3], ['grid-video-2-2.mp4', 5, 2]]);
  const wide = planGrid(vbase, [line('seed', '1..17')]);
  const j3 = videoJobs(exportedManifest(buildManifest('v', vbase, wide, done(wide), 'now')));
  assert.deepEqual(j3.map(j => j.columns * j.rows), [4, 4, 4, 4, 1]);
  assert.ok(j3.every(j => j.columns * j.rows <= 16));
});

test('share-safe manifests drop prompts, LoRAs and per-cell settings but keep the axis labels', () => {
  const plan = planGrid(base, [line('steps', '4, 8')]);
  const m = shareSafeManifest(buildManifest('s', base, plan, done(plan), 'now'));
  assert.equal(m.shareSafe, true);
  assert.equal(JSON.stringify(m).includes('secret prompt'), false);
  assert.equal(JSON.stringify(m).includes('a red car'), false);
  assert.deepEqual(m.axes[0].values, ['4', '8']);
  assert.equal(m.cells[0].file, '/out/0.mp4');
});

test('side-by-side comparison matches axes by kind and value label, reports missing and fixed axes', () => {
  const a = buildManifest('a', base, planGrid(base, [line('steps', '4, 8'), line('cfg', '1, 2', undefined, 1)]), new Map(), 'now');
  const bPlan = planGrid(base, [line('cfg', '2, 1'), line('steps', '8, 4', undefined, 1), line('seed', '5, 6', undefined, 2)]);
  const b: GridManifest = buildManifest('b', base, bPlan, done(bPlan), 'now');
  assert.deepEqual(compareAxes(a, b), { map: [1, 0], missing: [], fixed: ['seed'] });
  // a: steps=8 (x1), cfg=2 (y1) -> b: cfg=2 is x0, steps=8 is y0, seed held at its first value.
  assert.equal(compareCell(a, b, [1, 1])?.key, '0-0-0');
  const c = buildManifest('c', base, planGrid(base, [line('sampler', 'euler')]), new Map(), 'now');
  assert.deepEqual(compareAxes(a, c).missing, ['steps', 'cfg']);
  assert.equal(compareCell(buildManifest('d', base, planGrid(base, [line('steps', '12')]), new Map(), 'now'), b, [0]), undefined);
});

test('saved grids parse back with their lines and options; foreign or damaged files are refused', () => {
  const text = JSON.stringify({ format: 'deas-grid-config', version: 1, id: 'g1', name: 'Mine', lines: [{ id: 'a', kind: 'steps', values: '4..8' }, { id: 'b', kind: 'prompt', values: 'x', find: 'red' }],
    keepGoing: false, video: { enabled: false, audio: { x: 1, y: 0 } }, shareSafe: true, createdAt: 'c', updatedAt: 'u', last: { format: 'deas-grid', version: 1, axes: [], base: {}, cells: [{ key: '0', coords: [0], labels: ['4'], state: 'done' }, { bad: true }] } });
  const g = parseSavedGrid(text)!;
  assert.deepEqual([g.name, g.lines.length, g.lines[1].find, g.keepGoing, g.video, g.shareSafe, g.last?.cells.length], ['Mine', 2, 'red', false, { enabled: false, audio: { x: 1, y: 0 } }, true, 1]);
  assert.equal(parseSavedGrid('{"format":"deas-movie"}'), null);
  assert.equal(parseSavedGrid(text.replace('"steps"', '"nonsense"')), null);
  assert.equal(parseSavedGrid('{'), null);
});

test('the viewer lists the comparison videos of the folder', () => {
  const plan = planGrid(base, [line('steps', '4')]);
  const html = gridHtml({ ...buildManifest('v', base, plan, new Map(), 'now'), videos: [{ file: 'grid-video-1.mp4', page: [], part: 1, columns: 1, rows: 1, cells: ['0'] }] }, { videos: 'Comparison videos' });
  assert.ok(html.includes('"videos":[{"file":"grid-video-1.mp4"'));
  assert.ok(html.includes("m.videos&&m.videos.length"));
});

test('the overview picture of any allowed grid stays small enough to be written', () => {
  const axes = (x: number, y: number) => ({ axes: [x, y].map(n => ({ kind: 'seed' as const, values: Array.from({ length: n }, (_, i) => String(i)) })) });
  // A 1 × 100 grid of portrait cells was 512 × 74 948 px: the browser refuses such a canvas and the whole export failed.
  for (const [x, y, aspect] of [[1, 100, 832 / 1216], [100, 1, 1], [32, 32, 9 / 16], [10, 100, 16 / 9], [100, 10, 9 / 16]] as const) {
    const l = gridImageLayout(axes(x, y), aspect, gridCellWidth(axes(x, y), aspect));
    assert.ok(l.width <= 16_000 && l.height <= 16_000 && l.width * l.height <= 32_000_000, `${x}×${y}: ${l.width}×${l.height}`);
  }
  assert.equal(gridCellWidth(axes(4, 4), 1), 512, 'an ordinary grid keeps its size');
});
