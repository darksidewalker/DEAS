import { adopt, evidence, heldJob, historicalImage, mountMoss, mossNodes, openHistoryRecord, recentHistoryRecord, settingsDrop } from './Workbench.testHarness';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels } from '../../lib/models';
import { compileRecipe } from '../../lib/execution';
import { runWorkbenchJob, type JobStatus } from '../../lib/jobs';
import { captureStudioSettings } from '../../lib/preferences';
import { readImageMetadata } from '../../lib/imageMetadata';
import { regionNodes, regionSpecs, type RegionRow } from '../../lib/regions';

const fox: RegionRow = { on: true, prompt: 'a red fox', weight: 2, x: 0, y: 0, width: 0.5, height: 1 };
const owl: RegionRow = { on: true, prompt: 'a blue owl', weight: 1.5, x: 0.5, y: 0, width: 0.5, height: 1 };
const props = { endpoint: evidence.baseUrl, roots: { models: '/m', input: '/env/ComfyUI/input', output: '/env/ComfyUI/output' } };
const run = () => screen.getByRole('button', { name: 'Run' }) as HTMLButtonElement;
const planned = () => JSON.parse(document.querySelector('[data-plan-intent]')!.textContent!);
const opener = () => document.querySelector<HTMLButtonElement>('[data-open-regions]')!;
async function mount(rows: RegionRow[], o: { nodes?: string[]; planVisible?: boolean; props?: object } = {}) {
  localStorage.setItem('deas.pref.studio.run.regions', JSON.stringify(rows));
  localStorage.setItem('deas.pref.studio.run.positive', JSON.stringify('a forest'));
  vi.mocked(scanModels).mockResolvedValue([{ category: 'checkpoints', name: 'a.safetensors', family: 'sdxl', path: '/m/a', size: 1, info: null }]);
  vi.mocked(checkRecipePrerequisites).mockResolvedValue({ ...evidence, allowlist: { ...evidence.allowlist, nodes: [...evidence.allowlist.nodes, ...(o.nodes ?? regionNodes(false))] } });
  vi.mocked(runWorkbenchJob).mockResolvedValue(heldJob('regions', 'queued', evidence.baseUrl) as JobStatus);
  const view = render(<I18nProvider><Workbench {...props} {...o.props} planVisible={o.planVisible}/></I18nProvider>);
  if (o.planVisible) await waitFor(() => expect(document.querySelector('[data-plan-intent]')).not.toBeNull());
  else await waitFor(() => expect(opener()).not.toBeNull());
  return view;
}

test('regions drawn in the editor enter the text-to-image intent, the plan and the saved settings', async () => {
  const view = await mount([]);
  expect(opener().getAttribute('aria-expanded')).toBe('false');
  fireEvent.click(opener());
  fireEvent.click(screen.getByRole('button', { name: 'Add region' }));
  await waitFor(() => expect(run().title).toContain('Region 1 has no prompt'));
  expect(run().disabled).toBe(true);
  fireEvent.change(screen.getByRole('textbox', { name: 'Prompt of region 1' }), { target: { value: 'a red fox' } });
  fireEvent.click(document.querySelector('[data-region-close]')!);
  expect(document.activeElement).toBe(opener());
  await waitFor(() => expect(run().disabled).toBe(false));
  expect(opener().querySelector('.wb-dock-badge')!.textContent).toBe('1');
  fireEvent.click(run());
  await waitFor(() => expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
  expect(vi.mocked(runWorkbenchJob).mock.calls[0][1]).toMatchObject({ positivePrompt: 'a forest', regions: [{ area: { x: 0, y: 0, width: 0.5, height: 1 }, prompt: 'a red fox', weight: 2 }] });
  expect(captureStudioSettings()['studio.run.regions']).toEqual([fox]);
  view.rerender(<I18nProvider><Workbench {...props} planVisible/></I18nProvider>);
  await waitFor(() => expect(document.querySelector('[data-plan-regions]')?.textContent).toBe('0, 0 · 50 × 100 % · strength 2 · a red fox'));
});
test('without an active region the intent has no regions field', async () => {
  await mount([{ ...fox, on: false }], { planVisible: true });
  expect(planned()).not.toHaveProperty('regions');
});
test('missing nodes block Run by reason until the regions are off', async () => {
  await mount([fox], { nodes: [] });
  await waitFor(() => expect(run().title).toContain('Regions need core ComfyUI nodes'));
  fireEvent.click(opener());
  fireEvent.click(screen.getByRole('checkbox', { name: 'Region 1' }));
  await waitFor(() => expect(run().disabled).toBe(false));
});
test('editing a picture keeps the regions, sends none and says so', async () => {
  vi.mocked(invoke).mockResolvedValue({ path: '/env/ComfyUI/input', parent: '/', entries: [{ name: 'source.png', path: '/env/ComfyUI/input/source.png', kind: 'file', media: 'image', size: 1, modified: 1 }], truncated: false });
  await mount([fox]);
  expect(document.querySelector('[data-regions-held]')).toBeNull();
  fireEvent.click(await screen.findByRole('button', { name: 'source.png' })); adopt();
  await waitFor(() => expect(document.querySelector('[data-regions-held]')?.textContent).toContain('text to image'));
  expect(opener().querySelector('.wb-dock-badge')).toBeNull();
  expect(captureStudioSettings()['studio.run.regions']).toEqual([fox]);
});
test('Beginner has no regions and sends none', async () => {
  localStorage.setItem('deas.pref.studio.run.regions', JSON.stringify([fox]));
  vi.mocked(scanModels).mockResolvedValue([{ category: 'checkpoints', name: 'a.safetensors', family: 'sdxl', path: '/m/a', size: 1, info: null }]);
  const view = render(<I18nProvider><Workbench {...props}/></I18nProvider>);
  await waitFor(() => expect(opener()).not.toBeNull());
  view.rerender(<I18nProvider><Workbench {...props} beginner beginnerPage="generate"/></I18nProvider>);
  await waitFor(() => expect(captureStudioSettings()['studio.run.regions']).toEqual([]));
  expect(opener()).toBeNull();
  view.rerender(<I18nProvider><Workbench {...props}/></I18nProvider>);
  await waitFor(() => expect(captureStudioSettings()['studio.run.regions']).toEqual([fox]));
});
test('a saved picture brings its regions back; one without clears them', async () => {
  await mount([owl]);
  const intent = { ...historicalImage, regions: regionSpecs([fox, owl]) };
  const allow = { ...evidence.allowlist, nodes: [...evidence.allowlist.nodes, ...regionNodes(false)] };
  vi.mocked(readImageMetadata).mockResolvedValue([['prompt', JSON.stringify(compileRecipe(intent, allow).graph)]]);
  settingsDrop('/outside/regions.png');
  await waitFor(() => expect(captureStudioSettings()['studio.run.regions']).toEqual([fox, owl]));
  expect(captureStudioSettings()['studio.run.positive']).toBe(historicalImage.positivePrompt);
  vi.mocked(readImageMetadata).mockResolvedValue([['prompt', JSON.stringify(compileRecipe(historicalImage, allow).graph)]]);
  settingsDrop('/outside/plain.png');
  await waitFor(() => expect(captureStudioSettings()['studio.run.regions']).toEqual([]));
});
test('Recent generations bring the regions back', async () => {
  vi.mocked(invoke).mockImplementation(async command => command === 'native_jobs_history' ? { schemaVersion: 1, records: [recentHistoryRecord({ ...historicalImage, regions: regionSpecs([fox]) })], readOnly: false, error: null } : command === 'native_jobs_history_outputs' ? [] : { path: '/env/ComfyUI/output', parent: '/env', entries: [], truncated: false });
  await mount([]);
  await openHistoryRecord();
  fireEvent.click(document.querySelector('[data-history-apply]')!);
  await waitFor(() => expect(captureStudioSettings()['studio.run.regions']).toEqual([fox]));
});
test('a picture drawn from Chat takes its own prompt, not the regions', async () => {
  const onChatRender = vi.fn();
  const view = await mount([fox], { props: { onChatRender } });
  await waitFor(() => expect(run().disabled).toBe(false));
  view.rerender(<I18nProvider><Workbench {...props} onChatRender={onChatRender} chatRender={{ id: 'r1', target: 'illustrious', label: 'Illustrious XL', positive: 'a lighthouse', negative: '' }}/></I18nProvider>);
  await waitFor(() => expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
  const sent = vi.mocked(runWorkbenchJob).mock.calls[0][1];
  expect(sent).toMatchObject({ positivePrompt: 'a lighthouse' });
  expect(sent).not.toHaveProperty('regions');
});

const night = 'dials/moss_night.safetensors', motion = 'dials/h3_motion.safetensors';
test('MOSS-Image has its own dial rows: sent as constant rows, without the rack timeline or Create', async () => {
  localStorage.setItem('deas.pref.studio.run.dials', JSON.stringify([{ dial: motion, strength: 1.5, on: true }]));
  localStorage.setItem('deas.pref.studio.run.imageDials', JSON.stringify({ 'krea-2': [{ dial: 'dials/krea.safetensors', strength: -2 }] }));
  const nodes = [...mossNodes, 'MAIDialRack'];
  const bare = { version: 2, neg: {}, pos: { useful: 4, overcook: 8 } };
  await mountMoss(nodes);
  vi.mocked(checkRecipePrerequisites).mockResolvedValue({ ...evidence, allowlist: { ...evidence.allowlist, diffusionModels: ['moss.safetensors'], textEncoders: ['qwen3.5_9b.safetensors'], vaes: ['flux2-vae.safetensors'], nodes, clipTypes: ['moss_image'], loras: [night, motion] } });
  vi.mocked(invoke).mockImplementation(async c => c === 'native_dial_catalog' ? { dials: [{ dial: night, family: 'MOSS-Image', mode: 'post', info: bare }, { dial: motion, family: 'MiniMax H3', mode: 'post', info: bare }], dropped: 0, truncated: false } : { path: '/input', parent: '/', entries: [], truncated: false });
  const open = await waitFor(() => { const b = document.querySelector<HTMLButtonElement>('[data-open-dials]')!; expect(b).not.toBeNull(); return b; });
  // The H3 rows and the Krea 2 rows are other lists.
  expect(open.querySelector('.wb-dock-badge')).toBeNull();
  fireEvent.click(open);
  const add = () => document.querySelector<HTMLSelectElement>('[data-dial-add]')!;
  // The other family's file is not offered once the catalog is read.
  await waitFor(() => expect(Array.from(add().options).map(o => o.value)).toEqual(['', night]));
  expect(document.querySelector('[data-dial-rack-open], [data-dial-create-open]')).toBeNull();
  expect(document.querySelector('[data-dial-presets-open]')).not.toBeNull();
  expect(document.querySelector('.wb-dials-hint')!.textContent).toContain('MOSS-Image');
  fireEvent.change(add(), { target: { value: night } });
  // The recorded useful strength starts the row; the slider reaches ±8 here.
  expect(screen.getByRole('slider', { name: 'Strength of moss_night' })).toMatchObject({ value: '4', min: '-8', max: '8' });
  expect(captureStudioSettings()['studio.run.imageDials']).toEqual({ 'krea-2': [{ dial: 'dials/krea.safetensors', strength: -2 }], 'moss-image': [{ dial: night, strength: 4, on: true }] });
  expect(captureStudioSettings()['studio.run.dials']).toEqual([{ dial: motion, strength: 1.5, on: true }]);
  fireEvent.click(screen.getAllByRole('button', { name: 'Close' }).at(-1)!);
  await waitFor(() => expect(run().disabled).toBe(false));
  fireEvent.click(run());
  await waitFor(() => expect(runWorkbenchJob).toHaveBeenCalledTimes(1));
  expect(vi.mocked(runWorkbenchJob).mock.calls[0][1]).toMatchObject({ family: 'moss-image', dials: [{ dial: night, strength: 4 }] });
});
test('a MOSS-Image file brings its dial rows back into the MOSS list; an SDXL checkpoint has no dials', async () => {
  const nodes = [...mossNodes, 'MAIDialRack'], split = { diffusionModels: ['moss.safetensors'], textEncoders: ['qwen3.5_9b.safetensors'], vaes: ['flux2-vae.safetensors'], clipTypes: ['moss_image'], loras: [night] };
  localStorage.setItem('deas.pref.studio.run.imageDials', JSON.stringify({ 'moss-image': [{ dial: 'dials/old.safetensors', strength: 1 }] }));
  await mountMoss(nodes);
  const intent = { ...historicalImage, checkpoint: 'moss.safetensors', family: 'moss-image', diffusion: { textEncoder: 'qwen3.5_9b.safetensors', clipType: 'moss_image', vae: 'flux2-vae.safetensors', family: 'moss-image' }, dials: [{ dial: night, strength: -3 }] };
  vi.mocked(readImageMetadata).mockResolvedValue([['prompt', JSON.stringify(compileRecipe(intent, { ...evidence.allowlist, ...split, nodes }).graph)]]);
  settingsDrop('/outside/moss.png');
  await waitFor(() => expect(captureStudioSettings()['studio.run.imageDials']).toEqual({ 'moss-image': [{ dial: night, strength: -3, on: true }] }));
  fireEvent.change(screen.getByLabelText('Checkpoint'), { target: { value: 'a.safetensors' } });
  await waitFor(() => expect(document.querySelector('[data-open-dials]')).toBeNull());
});
