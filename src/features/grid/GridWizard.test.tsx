import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { GridWizard } from './GridWizard';
import type { GridBase } from '../../lib/grid';
import type { WizardHandoff, WizardRun } from '../../lib/wizards';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true, convertFileSrc: (p: string) => `asset://${p}` }));

const h3 = { name: 'MiniMaxH3/h3_turbo.safetensors', path: '/m/h3', family: 'minimax-h3' };
const h3b = { name: 'MiniMaxH3/h3_base.safetensors', path: '/m/h3b', family: 'minimax-h3' };
const base: GridBase = {
  pipeline: 't2i', media: 'image', model: h3, models: [h3, h3b], positive: 'a __color__ car', negative: '', seed: 42, wildcardSeed: 7,
  steps: 8, cfg: 1, sampler: 'euler', scheduler: 'simple', width: 1024, height: 768, loras: [],
  samplers: ['euler', 'er_sde'], schedulers: ['simple', 'beta'], loraNames: ['MiniMaxH3/style.safetensors'],
};
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]);
let presets: { name: string; settings: Record<string, unknown> }[] = [];
let store = new Map<string, any>();
const calls = (name: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === name).map(([, a]) => a as Record<string, any>);

beforeEach(() => {
  localStorage.clear(); localStorage.setItem('deas.locale.v1', 'en');
  presets = []; store = new Map();
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value(this: HTMLDialogElement) { this.open = true; } });
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value(this: HTMLDialogElement) { this.open = false; } });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_grid_export') return '/out/grids/' + a.request.name;
    if (command === 'native_grid_finish' || command === 'native_media_reveal' || command === 'native_grid_delete') return undefined;
    if (command === 'native_grid_video') return { path: '/out/grids/x/' + a.request.output, encoder: 'av1_nvenc', labels: true, width: 1, height: 1 };
    if (command === 'native_grid_check') return a.files.map((f: string) => !f.includes('gone'));
    if (command === 'native_wildcard_choices') return a.name === 'color' ? ['red', 'deep blue, glossy'] : [];
    if (command === 'native_presets_read') return presets;
    if (command === 'native_grid_list') return { grids: [...store.values()].map(g => ({ id: g.id, name: g.name, cells: g.last?.cells.length ?? 0, done: g.last?.cells.filter((c: { state: string }) => c.state === 'done').length ?? 0, updated: 1 })), damaged: 0 };
    if (command === 'native_grid_save') { const g = JSON.parse(a.grid); store.set(g.id, g); return g.id; }
    if (command === 'native_grid_open') return JSON.stringify(store.get(a.id));
    throw new Error(`Unexpected ${command}`);
  });
  // jsdom has no canvas or image decoding: a stub context and a PNG blob are enough to drive the export.
  const ctx = { fillRect: vi.fn(), fillText: vi.fn(), drawImage: vi.fn(), measureText: (s: string) => ({ width: s.length * 8 }), set fillStyle(_: string) {}, set font(_: string) {}, set textAlign(_: string) {}, set textBaseline(_: string) {} };
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(ctx as never);
  vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation(function (done: BlobCallback) { done(new Blob([PNG], { type: 'image/png' })); });
  vi.stubGlobal('fetch', vi.fn(async () => ({ ok: true, blob: async () => new Blob([PNG]) })));
  vi.stubGlobal('createImageBitmap', vi.fn(async () => ({ width: 1024, height: 768, close: vi.fn() })));
});
afterEach(() => { cleanup(); vi.resetAllMocks(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

function harness(gridBase: GridBase | undefined = base) {
  const sent: Omit<WizardHandoff, 'n'>[] = [];
  let n = 10;
  const onPrepare = vi.fn((h: Omit<WizardHandoff, 'n'>) => { sent.push(h); n++; });
  const el = (outcome?: { n: number; error?: string; run?: WizardRun }) => <I18nProvider><GridWizard base={gridBase} onPrepare={onPrepare} handoff={n} outcome={outcome}/></I18nProvider>;
  const view = render(el());
  const reply = (run?: WizardRun, error?: string) => view.rerender(el({ n, ...(run ? { run } : {}), ...(error ? { error } : {}) }));
  return { sent, onPrepare, view, reply, last: () => n };
}
const lineAt = (i: number) => document.querySelectorAll<HTMLElement>('[data-grid-line]')[i];
const setValues = (i: number, text: string) => fireEvent.change(lineAt(i).querySelector('[data-grid-line-values]')!, { target: { value: text } });

it('previews the Cartesian cell count, marks values Generate does not offer and keeps Run blocked until a cell can render', async () => {
  harness();
  expect(screen.getByText(/h3_turbo · Image · 1024×768 · 8 steps · CFG 1 · euler \/ simple · seed 42/)).toBeTruthy();
  expect((document.querySelector('[data-grid-run]') as HTMLButtonElement).disabled).toBe(true);
  setValues(0, 'h3_turbo, h3_base, nope');
  expect(lineAt(0).querySelector('[data-grid-line-error]')?.textContent).toBe('“nope” is not a model Generate offers for this pipeline.');
  fireEvent.click(document.querySelector('[data-grid-line-new]')!);
  fireEvent.change(lineAt(1).querySelector('[data-grid-line-kind]')!, { target: { value: 'steps' } });
  setValues(1, '4..6');
  expect(document.querySelector('[data-grid-count]')?.textContent).toBe('9 cells: 6 to render, 0 skipped, 3 invalid');
  expect(lineAt(1).querySelector('[data-grid-line-role]')?.textContent).toBe('Y');
  expect((document.querySelector('[data-grid-run]') as HTMLButtonElement).disabled).toBe(false);
});

it('fills a prompt-replace line from the wildcard list named in its find text', async () => {
  harness();
  fireEvent.change(lineAt(0).querySelector('[data-grid-line-kind]')!, { target: { value: 'prompt' } });
  fireEvent.change(lineAt(0).querySelector('[data-grid-line-find]')!, { target: { value: '__color__' } });
  fireEvent.click(within(lineAt(0)).getByRole('button', { name: 'Fill from wildcard' }));
  await waitFor(() => expect((lineAt(0).querySelector('[data-grid-line-values]') as HTMLInputElement).value).toBe('red || deep blue, glossy'));
  expect(calls('native_wildcard_choices')[0]).toEqual({ name: 'color', offset: 0 });
  expect(document.querySelector('[data-grid-count]')?.textContent).toBe('2 cells: 2 to render, 0 skipped, 0 invalid');
});

it('runs every cell through Generate one after the other, restores the draft, then exports cells, grid picture and HTML into one folder', async () => {
  const h = harness();
  setValues(0, 'h3_turbo, h3_base');
  fireEvent.click(document.querySelector('[data-grid-run]')!);
  expect(h.sent[0]).toMatchObject({ wizard: 'grid', source: 'grid', pipeline: 't2i', run: true, model: { path: '/m/h3' }, grid: { cell: { model: h3, seed: 42, wildcardSeed: 7, positive: 'a __color__ car' } } });
  h.reply({ state: 'running', value: 3, max: 8 });
  expect(document.querySelector('[data-grid-progress]')?.textContent).toBe('Cell 1 of 2: h3_turbo — Drawing… 3/8');
  const settings = { model: h3.name, positive: 'a red car', negative: '', seed: 42, steps: 8, cfg: 1, sampler: 'euler', scheduler: 'simple', width: 1024, height: 768, loras: [] };
  h.reply({ state: 'succeeded', picture: { path: '/out/job1/a.png', width: 1024, height: 768, seed: 42, checkpoint: h3.name, ms: 4200, settings } });
  expect(h.sent[1]).toMatchObject({ grid: { cell: { model: h3b } }, run: true });
  h.reply({ state: 'failed', error: 'out of memory' });
  // The last cell settles: Generate's draft is restored before anything is saved.
  expect(h.sent[2]).toMatchObject({ source: 'grid', grid: { restore: true } });
  expect(h.sent[2].run).toBeUndefined();
  h.reply({ state: 'succeeded' });
  await waitFor(() => expect(calls('native_grid_export')).toHaveLength(1));
  const req = calls('native_grid_export')[0].request;
  expect(req.name).toMatch(/^grid-\d{8}-\d{4}$/);
  expect(req.files).toEqual([{ source: '/out/job1/a.png', target: 'cells/c0.png' }]);
  expect(req.pictures.map((p: { target: string }) => p.target)).toEqual(['grid-1.png']);
  expect(req.texts).toEqual([]);
  expect(req.clean).toBe(false);
  await waitFor(() => expect(calls('native_grid_finish')).toHaveLength(1));
  const finish = calls('native_grid_finish')[0].request;
  expect(finish.folder).toBe('/out/grids/' + req.name);
  expect(finish.texts.map((t: { target: string }) => t.target)).toEqual(['index.html', 'grid.json']);
  const manifest = JSON.parse(finish.texts[1].content);
  expect(manifest.cells.map((c: { state: string }) => c.state)).toEqual(['done', 'failed']);
  expect(manifest.cells[0]).toMatchObject({ file: 'cells/c0.png', ms: 4200, settings: { positive: 'a red car' } });
  expect(manifest.videos).toBeUndefined();
  expect(calls('native_grid_video')).toHaveLength(0);
  expect(manifest.cells[1].error).toBe('out of memory');
  await waitFor(() => expect(document.querySelector('[data-grid-exported]')?.textContent).toContain('/out/grids/'));
  expect(document.querySelector('[data-grid-cell="1"]')?.getAttribute('data-grid-cell-state')).toBe('failed');
  fireEvent.click(document.querySelector('[data-grid-reveal]')!);
  await waitFor(() => expect(calls('native_media_reveal')).toHaveLength(1));
});

it('stops after the current cell when asked, and stops on the first failure when continuing is off', async () => {
  const h = harness();
  setValues(0, 'h3_turbo, h3_base');
  fireEvent.click(document.querySelector('[data-grid-keep-going]')!);
  fireEvent.click(document.querySelector('[data-grid-run]')!);
  h.reply(undefined, 'Pick a model in Generate first.');
  expect(h.sent).toHaveLength(2);
  expect(h.sent[1].grid).toEqual({ restore: true });
  h.reply({ state: 'succeeded' });
  await waitFor(() => expect(document.querySelector('[data-grid-export-error]')?.textContent).toBe('No cell was rendered, so nothing was saved.'));
  expect(calls('native_grid_export')).toHaveLength(0);
});

it('asks for confirmation above 64 cells and says why it cannot run without a model or for music', () => {
  harness();
  fireEvent.change(lineAt(0).querySelector('[data-grid-line-kind]')!, { target: { value: 'seed' } });
  setValues(0, '1..65');
  expect((document.querySelector('[data-grid-run]') as HTMLButtonElement).disabled).toBe(true);
  expect(document.querySelector('[data-grid-blocked]')?.textContent).toBe('65 cells: confirm the size of this grid first.');
  fireEvent.click(within(document.querySelector('[data-grid-confirm]') as HTMLElement).getByRole('checkbox'));
  expect((document.querySelector('[data-grid-run]') as HTMLButtonElement).disabled).toBe(false);
  cleanup();
  harness({ ...base, media: null, pipeline: 't2m' });
  expect(document.querySelector('[data-grid-blocked]')?.textContent).toBe('Grids compare pictures or videos; music pipelines are not supported.');
});

const settings = (positive: string) => ({ model: h3.name, positive, negative: '', seed: 42, steps: 8, cfg: 1, sampler: 'euler', scheduler: 'simple', width: 1024, height: 768, loras: [] });
async function runTwoCells(h: ReturnType<typeof harness>, files: [string, string], states: ['succeeded' | 'failed', 'succeeded' | 'failed'] = ['succeeded', 'succeeded'], video = false) {
  for (const [i, file] of files.entries()) {
    h.reply(states[i] === 'succeeded' ? { state: 'succeeded', picture: { path: file, width: 1024, height: 768, seed: 42, checkpoint: h3.name, settings: settings('p'), ...(video ? { video: true } : {}) } } : { state: 'failed', error: 'boom' });
  }
  h.reply({ state: 'succeeded' });
}

it('video grids stitch a comparison video into the folder with the chosen sound, and the viewer lists it; share-safe drops settings and asks for clean copies', async () => {
  const h = harness({ ...base, media: 'video', pipeline: 't2v', seconds: 5 });
  setValues(0, 'h3_turbo, h3_base');
  fireEvent.click(document.querySelector('[data-grid-share-safe]')!);
  expect((document.querySelector('[data-grid-video]') as HTMLInputElement).checked).toBe(true);
  fireEvent.change(document.querySelector('[data-grid-video-audio]')!, { target: { value: '1-0' } });
  fireEvent.click(document.querySelector('[data-grid-run]')!);
  await runTwoCells(h, ['/out/j1/a.mp4', '/out/j2/b.mp4'], ['succeeded', 'succeeded'], true);
  await waitFor(() => expect(calls('native_grid_finish')).toHaveLength(1));
  expect(calls('native_grid_export')[0].request.clean).toBe(true);
  const v = calls('native_grid_video')[0].request;
  expect(v).toMatchObject({ output: 'grid-video-1.mp4', columns: 2, rows: 1, audio: 1, cells: [{ file: 'cells/c0.mp4', label: 'h3_turbo' }, { file: 'cells/c1.mp4', label: 'h3_base' }] });
  const manifest = JSON.parse(calls('native_grid_finish')[0].request.texts[1].content);
  expect(manifest.shareSafe).toBe(true);
  expect(manifest.videos).toEqual([{ file: 'grid-video-1.mp4', page: [], part: 1, columns: 2, rows: 1, cells: ['0', '1'], encoder: 'av1_nvenc' }]);
  expect(JSON.stringify(manifest)).not.toContain('a __color__ car');
  expect(manifest.cells[0].settings).toBeUndefined();
  await waitFor(() => expect(document.querySelector('[data-grid-videos]')?.textContent).toBe('1 comparison video(s) saved in the folder.'));
});

it('Resume reuses finished cells whose files still exist and renders only the rest; selected cells render again', async () => {
  const h = harness();
  setValues(0, 'h3_turbo, h3_base');
  fireEvent.click(document.querySelector('[data-grid-run]')!);
  await runTwoCells(h, ['/out/j1/a.png', '/out/j2/b.png'], ['succeeded', 'failed']);
  await waitFor(() => expect(calls('native_grid_finish')).toHaveLength(1));
  // A seed line: seed 42 is the draft's seed, so those cells match the first run; the finished one is reused, the failed one and the seed-7 cells render.
  fireEvent.click(document.querySelector('[data-grid-line-new]')!);
  fireEvent.change(lineAt(1).querySelector('[data-grid-line-kind]')!, { target: { value: 'seed' } });
  setValues(1, '42, 7');
  expect(document.querySelector('[data-grid-count]')?.textContent).toContain('1 already rendered');
  fireEvent.click(document.querySelector('[data-grid-resume]')!);
  await waitFor(() => expect(h.sent.length).toBe(4));
  expect(calls('native_grid_check').at(-1)).toEqual({ files: ['/out/grids/' + calls('native_grid_export')[0].request.name + '/cells/c0.png'] });
  // Cells of one model run together: h3_turbo at seed 7, then h3_base at 42 (failed before) and 7.
  expect(h.sent[3]).toMatchObject({ grid: { cell: { model: h3, seed: 7 } } });
  expect(document.querySelector('[data-grid-cell="0-0"]')?.getAttribute('data-grid-cell-state')).toBe('done');
  h.reply({ state: 'succeeded', picture: { path: '/out/j3/b.png', width: 1, height: 1, seed: 42, checkpoint: h3b.name, settings: settings('p') } });
  h.reply({ state: 'succeeded', picture: { path: '/out/j4/c.png', width: 1, height: 1, seed: 42, checkpoint: h3.name, settings: settings('p') } });
  h.reply({ state: 'succeeded', picture: { path: '/out/j5/d.png', width: 1, height: 1, seed: 42, checkpoint: h3b.name, settings: settings('p') } });
  expect(h.sent.at(-1)?.grid).toEqual({ restore: true });
  h.reply({ state: 'succeeded' });
  await waitFor(() => expect(calls('native_grid_export')).toHaveLength(2));
  const files = calls('native_grid_export')[1].request.files.map((f: { source: string }) => f.source);
  expect(files[0]).toMatch(/cells\/c0\.png$/);
  // Select one finished cell and render only that one again.
  await waitFor(() => expect(document.querySelector('button[data-grid-cell="1-0"]')).toBeTruthy());
  fireEvent.click(document.querySelector('button[data-grid-cell="1-0"]')!);
  fireEvent.click(screen.getByRole('button', { name: 'Re-render selected (1)' }));
  await waitFor(() => expect(h.sent.at(-1)).toMatchObject({ run: true, grid: { cell: { model: h3b } } }));
  expect(h.sent.filter(x => x.run).length).toBe(6);
});

it('saves a grid with its lines and last run, reopens it, deletes it after confirming, and compares two saved grids side by side', async () => {
  const h = harness();
  fireEvent.change(document.querySelector('[data-grid-name]')!, { target: { value: 'Models A' } });
  setValues(0, 'h3_turbo, h3_base');
  fireEvent.click(document.querySelector('[data-grid-save]')!);
  await waitFor(() => expect(store.size).toBe(1));
  const [first] = [...store.values()];
  expect(first).toMatchObject({ format: 'deas-grid-config', version: 1, name: 'Models A', lines: [{ kind: 'model', values: 'h3_turbo, h3_base' }], keepGoing: true, video: { enabled: true, audio: 'none' }, shareSafe: false });
  fireEvent.click(document.querySelector('[data-grid-run]')!);
  await runTwoCells(h, ['/out/j1/a.png', '/out/j2/b.png']);
  await waitFor(() => expect(store.get(first.id).last?.cells.filter((c: { state: string }) => c.state === 'done')).toHaveLength(2));
  expect(store.get(first.id).last.folder).toMatch(/^\/out\/grids\//);
  // A copy with the same last run, then switch back and compare against the copy.
  fireEvent.click(document.querySelector('[data-grid-save-copy]')!);
  await waitFor(() => expect(store.size).toBe(2));
  const copy = [...store.values()].find(g => g.id !== first.id)!;
  await waitFor(() => expect((document.querySelector('[data-grid-saved-pick]') as HTMLSelectElement).value).toBe(copy.id));
  fireEvent.change(document.querySelector('[data-grid-saved-pick]')!, { target: { value: first.id } });
  await waitFor(() => expect(document.querySelector('[data-grid-saved-note]')?.textContent).toBe('Saved grid opened; 2 finished cells can be reused.'));
  expect((lineAt(0).querySelector('[data-grid-line-values]') as HTMLInputElement).value).toBe('h3_turbo, h3_base');
  await waitFor(() => expect(document.querySelector('[data-grid-compare-pick]')).toBeTruthy());
  fireEvent.change(document.querySelector('[data-grid-compare-pick]')!, { target: { value: copy.id } });
  await waitFor(() => expect(document.querySelector('[data-grid-compare-side]')).toBeTruthy());
  expect(document.querySelector('[data-grid-cell="compare-1"] img')?.getAttribute('src')).toMatch(/cells\/c1\.png$/);
  fireEvent.click(document.querySelector('[data-grid-delete]')!);
  await waitFor(() => expect(document.querySelector('[data-confirm-dialog]')).toBeTruthy());
  fireEvent.click(document.querySelector('[data-confirm-dialog]')!);
  await waitFor(() => expect(calls('native_grid_delete')).toEqual([{ id: first.id }]));
});

it('a preset line hands the preset\'s overrides over with each cell', () => {
  presets = [{ name: 'Fast', settings: { 'studio.run.steps': 4 } }];
  const h = harness();
  return waitFor(() => expect(calls('native_presets_read')).toHaveLength(1)).then(() => {
    fireEvent.change(lineAt(0).querySelector('[data-grid-line-kind]')!, { target: { value: 'preset' } });
    setValues(0, 'Fast');
    fireEvent.click(document.querySelector('[data-grid-run]')!);
    expect(h.sent[0].grid?.cell?.preset).toEqual({ name: 'Fast', settings: { 'studio.run.steps': 4 } });
  });
});

it('stays locked until its export is written, so no other grid can be opened or overwritten meanwhile', async () => {
  const h = harness();
  const pickBox = () => document.querySelector('[data-grid-saved-pick]') as HTMLSelectElement;
  const buttons = () => ['[data-grid-save]', '[data-grid-delete]', '[data-grid-run]'].map(s => (document.querySelector(s) as HTMLButtonElement).disabled);
  fireEvent.change(document.querySelector('[data-grid-name]')!, { target: { value: 'Grid A' } }); setValues(0, 'h3_turbo, h3_base');
  fireEvent.click(document.querySelector('[data-grid-save]')!); await waitFor(() => expect(store.size).toBe(1));
  let done!: () => void; const slow = new Promise<void>(r => { done = r; });
  const normal = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (c, x) => { if (c === 'native_grid_finish') await slow; return normal(c, x); });
  fireEvent.click(document.querySelector('[data-grid-run]')!);
  await runTwoCells(h, ['/out/j1/a.png', '/out/j2/b.png']);
  await waitFor(() => expect(calls('native_grid_finish')).toHaveLength(1));
  expect([pickBox().disabled, ...buttons()]).toEqual([true, true, true, true]);
  const saves = calls('native_grid_save').length;
  done();
  await waitFor(() => expect(pickBox().disabled).toBe(false));
  // Free again only after the saved grid got its result.
  expect(calls('native_grid_save')).toHaveLength(saves + 1);
  expect(buttons()).toEqual([false, false, false]);
});

it('a double click on Resume starts one run', async () => {
  const h = harness();
  setValues(0, 'h3_turbo, h3_base');
  fireEvent.click(document.querySelector('[data-grid-run]')!);
  await runTwoCells(h, ['/out/j1/a.png', ''], ['succeeded', 'failed']);
  await waitFor(() => expect((document.querySelector('[data-grid-resume]') as HTMLButtonElement)?.disabled).toBe(false));
  const before = h.onPrepare.mock.calls.length;
  let answer!: () => void; const slow = new Promise<void>(r => { answer = r; });
  const normal = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (c, x) => { if (c === 'native_grid_check') await slow; return normal(c, x); });
  const resume = document.querySelector('[data-grid-resume]')!;
  fireEvent.click(resume); fireEvent.click(resume);
  answer();
  await waitFor(() => expect(h.onPrepare.mock.calls.length).toBeGreaterThan(before));
  await new Promise(r => setTimeout(r, 20));
  expect(h.onPrepare.mock.calls.length).toBe(before + 1);
});

it('does not start while Generate runs a movie plan, and says why', () => {
  const onPrepare = vi.fn();
  render(<I18nProvider><GridWizard base={base} onPrepare={onPrepare} busyReason="Making the movie …"/></I18nProvider>);
  setValues(0, 'h3_turbo, h3_base');
  const run = document.querySelector('[data-grid-run]') as HTMLButtonElement;
  expect(run.disabled).toBe(true);
  expect(document.querySelector('[data-grid-blocked]')?.textContent).toBe('Making the movie …');
  fireEvent.click(run);
  expect(onPrepare).not.toHaveBeenCalled();
});
