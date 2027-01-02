import { adopt, evidence, h3VideoFiles, heldJob, historicalImage, openHistoryRecord, recentHistoryRecord, videoEvidence } from './Workbench.testHarness';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels } from '../../lib/models';
import { runWorkbenchJob } from '../../lib/jobs';
import { captureStudioSettings } from '../../lib/preferences';
import type { GridBase } from '../../lib/grid';
import type { WizardHandoff } from '../../lib/wizards';

const pref = (key: string, value: unknown) => localStorage.setItem(`deas.pref.studio.run.${key}`, JSON.stringify(value));
const props = { endpoint: evidence.baseUrl, roots: { models: '/m', input: '/env/ComfyUI/input', output: '/env/ComfyUI/output' } };
const planned = () => JSON.parse(document.querySelector('[data-plan-intent]')!.textContent!);
const field = (name: string) => document.querySelector<HTMLInputElement>(`[data-num="${name}"]`)!;
const resolution = () => document.querySelector<HTMLSelectElement>('[data-resolution]')!;
async function mount(video = false, onGridBase?: (base: GridBase) => void) {
  pref('positive', 'a forest'); pref('aspect', '16:9');
  if (video) pref('pipeline', 't2v');
  vi.mocked(scanModels).mockResolvedValue(video ? h3VideoFiles() : [{ category: 'checkpoints', name: 'a.safetensors', family: 'sdxl', path: '/m/a', size: 1, info: null }]);
  vi.mocked(checkRecipePrerequisites).mockResolvedValue(video ? videoEvidence : evidence);
  vi.mocked(runWorkbenchJob).mockResolvedValue(heldJob('exact', 'queued', evidence.baseUrl));
  const view = render(<I18nProvider><Workbench {...props} onGridBase={onGridBase}/></I18nProvider>);
  await waitFor(() => expect(resolution()).not.toBeNull());
  return view;
}

test('exact 1080p renders 1920 × 1088, saves 1920 × 1080 and says so', async () => {
  const view = await mount();
  fireEvent.change(resolution(), { target: { value: 'exact 1080p' } });
  expect(document.querySelector('[data-exact-size]')?.textContent).toContain('Renders 1920 × 1088, saves exactly 1920 × 1080');
  expect([field('width').value, field('height').value]).toEqual(['1920', '1080']);
  const run = screen.getByRole('button', { name: 'Run' });
  await waitFor(() => expect(run).toHaveProperty('disabled', false));
  fireEvent.click(run);
  await waitFor(() => expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
  expect(vi.mocked(runWorkbenchJob).mock.calls[0][1]).toMatchObject({ width: 1920, height: 1088, exactSize: { width: 1920, height: 1080 } });
  view.rerender(<I18nProvider><Workbench {...props} planVisible/></I18nProvider>);
  await waitFor(() => expect(document.body.textContent).toContain('1920 × 1080'));
  expect(captureStudioSettings()['studio.run.resolution']).toBe('exact 1080p');
});

test('a video takes the exact size too, and a typed one is kept as typed', async () => {
  const view = await mount(true);
  fireEvent.change(resolution(), { target: { value: 'exact 720p' } });
  fireEvent.change(field('height'), { target: { value: '700' } }); fireEvent.blur(field('height'));
  await waitFor(() => expect(resolution().value).toBe('exact'));
  expect([field('width').value, field('height').value]).toEqual(['1280', '700']);
  view.rerender(<I18nProvider><Workbench {...props} planVisible/></I18nProvider>);
  await waitFor(() => expect(planned()).toMatchObject({ recipeId: 'video-generation', width: 1280, height: 704, exactSize: { width: 1280, height: 700 } }));
});

test('sizes on the grid and the ordinary choices send no exact size', async () => {
  const view = await mount();
  fireEvent.change(resolution(), { target: { value: 'exact 1440p' } });
  view.rerender(<I18nProvider><Workbench {...props} planVisible/></I18nProvider>);
  await waitFor(() => expect(planned().height).toBeGreaterThan(1439));
  expect(planned().exactSize).toEqual(planned().height === 1440 ? undefined : { width: 2560, height: 1440 });
  view.rerender(<I18nProvider><Workbench {...props}/></I18nProvider>);
  fireEvent.change(resolution(), { target: { value: '1080p' } });
  expect(document.querySelector('[data-exact-size]')).toBeNull();
  view.rerender(<I18nProvider><Workbench {...props} planVisible/></I18nProvider>);
  await waitFor(() => expect(planned()).not.toHaveProperty('exactSize'));
});

test.each([true, false])('Recent generations bring the size back as it was made (exact: %s)', async exact => {
  pref('resolution', exact ? 'model' : 'exact 1080p');
  const intent = { ...historicalImage, width: 1920, height: 1088, ...(exact ? { exactSize: { width: 1920, height: 1080 } } : {}) };
  vi.mocked(invoke).mockImplementation(async command => command === 'native_jobs_history' ? { schemaVersion: 1, records: [recentHistoryRecord(intent)], readOnly: false, error: null } : { path: '/env/ComfyUI/input', parent: '/', entries: [], truncated: false });
  await mount();
  await openHistoryRecord();
  await act(async () => { fireEvent.click(document.querySelector('[data-history-apply]')!); });
  await waitFor(() => expect(resolution().value).toBe(exact ? 'exact' : 'fixed'));
  expect([field('width').value, field('height').value]).toEqual(['1920', exact ? '1080' : '1088']);
});

test('a grid cell with a size off the model grid saves exactly that size, and the grid knows the exact size of the draft', async () => {
  const model = { name: 'a.safetensors', path: '/m/a' }, base = vi.fn<(b: GridBase) => void>();
  const view = await mount(false, base);
  fireEvent.change(resolution(), { target: { value: 'exact 1080p' } });
  const cell = (n: number, size: object): WizardHandoff => ({ n, wizard: 'grid', strategy: 'grid', pipeline: 't2i', source: 'grid', model, positive: 'a forest',
    grid: { cell: { model, loras: [], positive: 'a forest', negative: '', seed: 7, wildcardSeed: 3, ...size } }, run: true });
  const at = (wizard: WizardHandoff) => <I18nProvider><Workbench {...props} onGridBase={base} wizard={wizard}/></I18nProvider>;
  await waitFor(() => expect(base.mock.calls.at(-1)?.[0]).toMatchObject({ width: 1920, height: 1088, exactSize: { width: 1920, height: 1080 } }));
  view.rerender(at(cell(1, { width: 1280, height: 720, exact: true })));
  await waitFor(() => expect(runWorkbenchJob).toHaveBeenCalledTimes(1), { timeout: 8000 });
  const sent = vi.mocked(runWorkbenchJob).mock.calls[0][1] as { width: number; height: number; exactSize?: object };
  expect(sent.exactSize).toEqual(sent.height === 720 ? undefined : { width: 1280, height: 720 });
  expect(sent.height).toBeGreaterThan(719);
});

test('a project keeps the exact size', async () => {
  pref('resolution', 'model');
  const draft = { positivePrompt: 'a forest', negativePrompt: '', checkpoint: 'a.safetensors', width: 1920, height: 1088, exactSize: { width: 1920, height: 1080 }, steps: 20, cfg: 5, sampler: 'euler', scheduler: 'normal', seed: 4, denoise: .6, pipeline: 't2i' };
  vi.mocked(invoke).mockImplementation(async command => command === 'native_project_open' ? { id: 'p1', root: '/p', revision: 1, draft, input: null } : command === 'native_project_save' ? { id: 'p1', root: '/p', revision: 2, draft, input: null } : { path: '/', parent: '/', entries: [], truncated: false });
  await mount();
  const open = screen.getByRole('button', { name: 'Open project' });
  await waitFor(() => expect(open).toHaveProperty('disabled', false));
  fireEvent.click(open);
  await waitFor(() => expect(resolution().value).toBe('exact'));
  expect([field('width').value, field('height').value]).toEqual(['1920', '1080']);
  // Opening alone changes nothing; the next edit is saved with the exact size.
  expect(vi.mocked(invoke).mock.calls.some(([command]) => command === 'native_project_save')).toBe(false);
  fireEvent.change(screen.getByLabelText('Prompt'), { target: { value: 'a wood' } });
  await waitFor(() => expect(invoke).toHaveBeenCalledWith('native_project_save', expect.objectContaining({ draft: expect.objectContaining({ positivePrompt: 'a wood', width: 1920, height: 1088, exactSize: { width: 1920, height: 1080 } }) })), { timeout: 5000 });
});

test.each([['1080 × 1350 is padded and saved as it was', true, 1350, { width: 1088, height: 1408, exactSize: { width: 1080, height: 1350 } }], ['an older backend crops to the grid as before', false, 1350, { width: 1024, height: 1344 }],
  ['a picture on the grid is left alone', true, 1344, { width: 1088, height: 1344 }]] as const)('editing a picture at its own size: %s', async (_name, node, height, wanted) => {
  pref('inputScaling', 'off'); pref('pipeline', 'i2i');
  vi.mocked(invoke).mockImplementation(async command => command === 'native_media_star_status' ? { starred: false, unavailable: null } : { path: '/env/ComfyUI/input', parent: '/', entries: [{ name: 'source.png', path: '/env/ComfyUI/input/source.png', kind: 'file', symlink: false, media: 'image', size: 1, modified: 1 }], truncated: false });
  vi.mocked(scanModels).mockResolvedValue([{ category: 'checkpoints', name: 'a.safetensors', family: 'sdxl', path: '/m/a', size: 1, info: null }]);
  vi.mocked(checkRecipePrerequisites).mockResolvedValue({ ...evidence, allowlist: { ...evidence.allowlist, nodes: [...evidence.allowlist.nodes, ...(node ? ['DEAS_ExactSource'] : [])] } });
  pref('positive', 'a forest');
  const view = render(<I18nProvider><Workbench {...props}/></I18nProvider>);
  fireEvent.click(within(screen.getByRole('group', { name: 'Environment folders' })).getByRole('button', { name: 'Input' }));
  fireEvent.click(await screen.findByRole('button', { name: 'source.png' })); adopt();
  const source = (await screen.findAllByRole('img', { name: 'source.png' })).find(e => e.classList.contains('wb-zoomable'))!;
  Object.defineProperties(source, { naturalWidth: { value: height === 1344 ? 1088 : 1080 }, naturalHeight: { value: height } }); fireEvent.load(source);
  if (node && height === 1350) await waitFor(() => expect(document.querySelector('[data-exact-size]')?.textContent).toContain('Renders 1088 × 1408, saves exactly 1080 × 1350'));
  view.rerender(<I18nProvider><Workbench {...props} planVisible/></I18nProvider>);
  await waitFor(() => expect(planned()).toMatchObject(wanted));
  expect(planned()).not.toHaveProperty('inputResize');
  if (!('exactSize' in wanted)) expect(planned()).not.toHaveProperty('exactSize');
});
