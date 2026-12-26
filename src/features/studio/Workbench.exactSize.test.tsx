import { evidence, h3VideoFiles, heldJob, historicalImage, openHistoryRecord, recentHistoryRecord, videoEvidence } from './Workbench.testHarness';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels } from '../../lib/models';
import { runWorkbenchJob } from '../../lib/jobs';
import { captureStudioSettings } from '../../lib/preferences';

const pref = (key: string, value: unknown) => localStorage.setItem(`deas.pref.studio.run.${key}`, JSON.stringify(value));
const props = { endpoint: evidence.baseUrl, roots: { models: '/m', input: '/env/ComfyUI/input', output: '/env/ComfyUI/output' } };
const planned = () => JSON.parse(document.querySelector('[data-plan-intent]')!.textContent!);
const field = (name: string) => document.querySelector<HTMLInputElement>(`[data-num="${name}"]`)!;
const resolution = () => document.querySelector<HTMLSelectElement>('[data-resolution]')!;
async function mount(video = false) {
  pref('positive', 'a forest'); pref('aspect', '16:9');
  if (video) pref('pipeline', 't2v');
  vi.mocked(scanModels).mockResolvedValue(video ? h3VideoFiles() : [{ category: 'checkpoints', name: 'a.safetensors', family: 'sdxl', path: '/m/a', size: 1, info: null }]);
  vi.mocked(checkRecipePrerequisites).mockResolvedValue(video ? videoEvidence : evidence);
  vi.mocked(runWorkbenchJob).mockResolvedValue(heldJob('exact', 'queued', evidence.baseUrl));
  const view = render(<I18nProvider><Workbench {...props}/></I18nProvider>);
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
