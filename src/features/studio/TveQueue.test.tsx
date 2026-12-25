import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { TveQueue } from './TveQueue';
import { defaultTve } from './TvePostControls';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import type { MediaItem } from '../../lib/media';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => true), convertFileSrc: (p: string) => `asset://localhost/${p}` }));
vi.mock('../../lib/recipePrerequisites', () => ({ checkRecipePrerequisites: vi.fn() }));

const video = (path: string): MediaItem => ({ name: path.split('/').at(-1)!, path, src: `asset://${path}`, media: 'video' });
const info = (path: string, seconds: number, hasAudio = true) => ({ path, name: path.split('/').at(-1)!, seconds, width: 1216, height: 704, fpsNumerator: 24, fpsDenominator: 1, hasAudio, videoCodec: 'h264', pixelFormat: 'yuv420p', audioCodec: hasAudio ? 'aac' : null, sampleRate: hasAudio ? 48000 : null, channels: hasAudio ? 2 : null });
const SECONDS: Record<string, [number, boolean]> = { '/out/a.mp4': [10, true], '/out/b.mp4': [6, false] };
beforeEach(() => {
  localStorage.clear(); localStorage.setItem('deas.locale.v1', 'en'); vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(checkRecipePrerequisites).mockResolvedValue({ baseUrl: 'http://127.0.0.1:7801/', recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, allowlist: { nodes: ['RelayVSRConditioning', 'VSRDecode', 'DaSiWa_RTX_UpscalerRefiner', 'DaSiWa_RTX_FrameGeneration', 'FrameInterpolate', 'DaSiWa_SeamlessLoop', 'DaSiWa_RelayVSRMemorySaver'], checkpoints: [], samplers: [], schedulers: [] }, missingNodes: [], generationReady: false });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_tve_finish_inspect') return (a.paths as string[]).map(p => { if (!SECONDS[p]) throw 'TVE_FINISH_CLIP'; return info(p, ...SECONDS[p]); });
    return null;
  });
});
afterEach(() => { cleanup(); vi.resetAllMocks(); });
const mount = (picked: MediaItem | null = null) => render(<I18nProvider><TveQueue picked={picked} /></I18nProvider>);
const items = () => within(screen.getByRole('list', { name: 'Processing queue' }));
const summaries = () => Array.from(document.querySelectorAll('[data-tve-queue-summary]'));

it('starts empty, disables Add without a picked video, and adds the picked video for export; Export this video turns that off', async () => {
  const view = mount();
  expect(screen.getByText('Pick a video in the media list and add it to plan its processing.')).toBeTruthy();
  expect(screen.getByRole('button', { name: 'Add to queue' })).toHaveProperty('disabled', true);
  view.rerender(<I18nProvider><TveQueue picked={video('/out/a.mp4')} /></I18nProvider>);
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  expect(items().getByText('export')).toBeTruthy();
  fireEvent.click(items().getByRole('button', { name: /1\. / }));
  fireEvent.click(screen.getByRole('checkbox', { name: 'Export this video' }));
  expect(items().getByText('nothing planned')).toBeTruthy();
  expect(screen.getByText('0 to enhance · 0 exports · 1 unplanned')).toBeTruthy();
});

it('trim chips follow the cut points', async () => {
  mount(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  fireEvent.click(summaries()[0]);
  fireEvent.click(await screen.findByRole('checkbox', { name: 'Trim' }));
  fireEvent.change(screen.getByRole('spinbutton', { name: 'Start (s)' }), { target: { value: '2' } });
  fireEvent.change(screen.getByRole('spinbutton', { name: 'End (s)' }), { target: { value: '8.5' } });
  await waitFor(() => expect(items().getByText('trim 2.0–8.5 · export')).toBeTruthy());
});

it('the enhance snapshot is read from the saved settings at click time', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, relayVsr: true, relayScale: 2 }));
  mount(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  fireEvent.click(summaries()[0]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Enhance with the current settings' }));
  const stage = screen.getByRole('group', { name: 'Enhance' });
  await waitFor(() => expect(within(stage).getByText('RelayVSR ×2')).toBeTruthy());
});

it('two items in one group count as one export, and Process is ready once both are read', async () => {
  const view = mount(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  view.rerender(<I18nProvider><TveQueue picked={video('/out/b.mp4')} /></I18nProvider>);
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(2));
  fireEvent.click(summaries()[0]);
  { const box = screen.getByRole('textbox', { name: 'Merge group' }); fireEvent.change(box, { target: { value: 'A' } }); fireEvent.blur(box); }
  fireEvent.click(summaries()[1]);
  { const box = screen.getByRole('textbox', { name: 'Merge group' }); fireEvent.change(box, { target: { value: 'A' } }); fireEvent.blur(box); }
  await waitFor(() => expect(screen.getByText('0 to enhance · 1 exports · 0 unplanned')).toBeTruthy());
  await waitFor(() => expect(screen.getByRole('button', { name: 'Process' })).toHaveProperty('disabled', false));
});

it('a deleted video leaves the queue', async () => {
  mount(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  act(() => window.dispatchEvent(new CustomEvent('deas-media-deleted', { detail: { deleted: ['/out/a.mp4'], failed: [] } })));
  // The list itself is gone once the queue is empty.
  await waitFor(() => expect(screen.queryByRole('list', { name: 'Processing queue' })).toBeNull());
  expect(screen.getByText('Pick a video in the media list and add it to plan its processing.')).toBeTruthy();
});

it('a group name keeps its inner spaces while typing and commits on Enter', async () => {
  mount(video('/out/spaced.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  fireEvent.click(await screen.findByRole('button', { name: /1\. spaced\.mp4/ }));
  const box = screen.getByRole('textbox', { name: 'Merge group' });
  fireEvent.change(box, { target: { value: 'part one ' } });
  expect((box as HTMLInputElement).value).toBe('part one ');
  fireEvent.keyDown(box, { key: 'Enter' });
  fireEvent.blur(box);
  expect(await screen.findByText(/group part one \(1\)/)).toBeTruthy();
});

it('enabling enhance shows the per-item editor and toggling it changes the chip line', async () => {
  mount(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  fireEvent.click(summaries()[0]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Enhance with the current settings' }));
  const stage = screen.getByRole('group', { name: 'Enhance' });
  await waitFor(() => expect(within(stage).getByText('The current settings enable no enhancement.')).toBeTruthy());
  fireEvent.click(within(stage).getByRole('checkbox', { name: 'RelayVSR video upscale' }));
  await waitFor(() => expect(within(stage).getByText('RelayVSR ×2')).toBeTruthy());
});

it('two items keep independent enhance settings', async () => {
  const view = mount(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  view.rerender(<I18nProvider><TveQueue picked={video('/out/b.mp4')} /></I18nProvider>);
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(2));
  fireEvent.click(summaries()[0]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Enhance with the current settings' }));
  fireEvent.click(summaries()[1]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Enhance with the current settings' }));
  fireEvent.click(summaries()[0]);
  const stage = screen.getByRole('group', { name: 'Enhance' });
  fireEvent.click(within(stage).getByRole('checkbox', { name: 'RelayVSR video upscale' }));
  await waitFor(() => expect(within(stage).getByText('RelayVSR ×2')).toBeTruthy());
  expect(summaries()[0].textContent).toContain('RelayVSR ×2');
  expect(summaries()[1].textContent).not.toContain('RelayVSR');
  fireEvent.click(summaries()[1]);
  const secondStage = screen.getByRole('group', { name: 'Enhance' });
  await waitFor(() => expect(within(secondStage).getByText('The current settings enable no enhancement.')).toBeTruthy());
});

it('the reset button restores the stored enhance snapshot', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, relayVsr: true, relayScale: 2 }));
  mount(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  fireEvent.click(summaries()[0]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Enhance with the current settings' }));
  const stage = screen.getByRole('group', { name: 'Enhance' });
  await waitFor(() => expect(within(stage).getByText('RelayVSR ×2')).toBeTruthy());
  fireEvent.click(within(stage).getByRole('checkbox', { name: 'RelayVSR video upscale' }));
  await waitFor(() => expect(within(stage).getByText('The current settings enable no enhancement.')).toBeTruthy());
  fireEvent.click(within(stage).getByRole('button', { name: 'Use the current Enhance settings again' }));
  await waitFor(() => expect(within(stage).getByText('RelayVSR ×2')).toBeTruthy());
});

// --- P-09c Process / Stop wiring (real timers; the runner waits 1000 ms between job polls and 500 ms between export polls, so use 5000 ms waitFor timeouts) ---
const processButton = () => document.querySelector('[data-tve-queue-process]') as HTMLButtonElement | null;
const stateElement = (state: string) => document.querySelector(`[data-tve-queue-state="${state}"]`);
const invokeCalls = (command: string) => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === command);
const mountRun = (picked: MediaItem | null, endpoint = 'http://127.0.0.1:8188') => render(<I18nProvider><TveQueue picked={picked} endpoint={endpoint} /></I18nProvider>);
const installRunMocks = (pollState = 'succeeded') => {
  const job = { id: 'job-1', baseUrl: 'http://127.0.0.1:8188', promptId: 'p', state: 'queued', outputs: [], error: null, generationReady: false };
  const pollJob = { ...job, state: pollState, outputs: pollState === 'succeeded' ? [{ filename: 'clip_00001.mp4', subfolder: 'raw/tve', type: 'output', format: 'video/mp4' }] : [], ...(pollState === 'succeeded' ? { outputRoot: '/out' } : {}) };
  const snapshot = { jobs: [pollJob], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 3, stopping: false };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, any>;
    if (command === 'native_tve_finish_inspect') return (a.paths as string[]).map(p => { if (!SECONDS[p]) throw 'TVE_FINISH_CLIP'; return info(p, ...SECONDS[p]); });
    if (command === 'native_video_post_inspect_path') return { sourceId: '11111111-1111-1111-1111-111111111111', name: (a.path as string).split('/').at(-1)!, width: 1280, height: 720, fpsNumerator: 24, fpsDenominator: 1, durationSeconds: 2, pixelFormat: 'yuv420p', fieldOrder: 'progressive', colorTransfer: 'bt709', audioStreams: 1, subtitleStreams: 0, blockers: [], timingVerified: false, processingReady: false };
    if (command === 'native_video_post_upload') return 'deas-input-1.mp4';
    if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 3, stopping: false };
    if (command === 'native_workbench_run') return job;
    if (command === 'native_workbench_poll') return snapshot;
    if (command === 'native_workbench_interrupt_running' || command === 'native_workbench_cancel_pending') return { ...job, state: 'cancelled' };
    if (command === 'native_tve_finish_start') return { id: 'fin-1', state: 'running', progress: 0, mode: 'encode', seconds: 2, path: null, error: null };
    if (command === 'native_tve_finish_status') return { id: 'fin-1', state: 'succeeded', progress: 1, mode: 'encode', seconds: 2, path: '/exports/final.mp4', error: null };
    return null;
  });
};

it('Process is disabled with Nothing planned to run on an empty queue, and enables once a planned video is read', async () => {
  const view = mountRun(null);
  expect(processButton()).toBeTruthy();
  expect(processButton()!.disabled).toBe(true);
  expect(processButton()!.title).toBe('Nothing planned to run.');
  view.rerender(<I18nProvider><TveQueue picked={video('/out/a.mp4')} endpoint="http://127.0.0.1:8188" /></I18nProvider>);
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  await waitFor(() => expect(processButton()!.disabled).toBe(false), { timeout: 5000 });
});

it('Process is disabled with Start the backend to enhance when an enhancement is planned and the endpoint is empty', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, denoise: true }));
  mountRun(video('/out/a.mp4'), '');
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  fireEvent.click(summaries()[0]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Enhance with the current settings' }));
  await waitFor(() => { expect(processButton()!.disabled).toBe(true); expect(processButton()!.title).toBe('Start the backend to enhance.'); }, { timeout: 5000 });
});

it('a full Process run enhances once, then exports the enhanced output and ends done', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, denoise: true }));
  installRunMocks();
  mountRun(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  fireEvent.click(summaries()[0]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Enhance with the current settings' }));
  await waitFor(() => expect(processButton()!.disabled).toBe(false), { timeout: 5000 });
  fireEvent.click(processButton()!);
  await waitFor(() => expect(stateElement('done')).toBeTruthy(), { timeout: 5000 });
  const runCalls = invokeCalls('native_workbench_run');
  expect(runCalls).toHaveLength(1);
  const intent = (runCalls[0][1] as Record<string, any>).intent as Record<string, any>;
  expect(intent.recipeId).toBe('video-enhance');
  expect(intent.sourceVideo).toBe('deas-input-1.mp4');
  const finishCalls = invokeCalls('native_tve_finish_start');
  expect(finishCalls).toHaveLength(1);
  const request = (finishCalls[0][1] as Record<string, any>).request as Record<string, any>;
  expect(request.clips).toHaveLength(1);
  expect(request.clips[0].path).toBe('/out/raw/tve/clip_00001.mp4');
  await waitFor(() => expect(processButton()!.disabled).toBe(false), { timeout: 5000 });
});

it('the per-item Process runs only that ungrouped video and leaves an unplanned row without a status', async () => {
  installRunMocks();
  const view = mountRun(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  view.rerender(<I18nProvider><TveQueue picked={video('/out/b.mp4')} endpoint="http://127.0.0.1:8188" /></I18nProvider>);
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(2));
  fireEvent.click(summaries()[1]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Export this video' }));
  await waitFor(() => expect(screen.getByText('0 to enhance · 1 exports · 1 unplanned')).toBeTruthy());
  const itemButtons = document.querySelectorAll('[data-tve-queue-process-item]');
  expect(itemButtons).toHaveLength(2);
  await waitFor(() => expect((itemButtons[0] as HTMLButtonElement).disabled).toBe(false), { timeout: 5000 });
  fireEvent.click(itemButtons[0]);
  await waitFor(() => expect(stateElement('done')).toBeTruthy(), { timeout: 5000 });
  const rows = items().getAllByRole('listitem');
  expect(rows[0].querySelector('[data-tve-queue-state="done"]')).toBeTruthy();
  expect(rows[1].querySelector('[data-tve-queue-state]')).toBeNull();
});

it('Stop while enhancing stops the job and never starts the export', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, denoise: true }));
  installRunMocks('running');
  mountRun(video('/out/a.mp4'));
  fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(items().getAllByRole('listitem')).toHaveLength(1));
  fireEvent.click(summaries()[0]);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Enhance with the current settings' }));
  await waitFor(() => expect(processButton()!.disabled).toBe(false), { timeout: 5000 });
  fireEvent.click(processButton()!);
  await waitFor(() => expect(stateElement('enhancing')).toBeTruthy(), { timeout: 5000 });
  fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
  await waitFor(() => expect(stateElement('stopped')).toBeTruthy(), { timeout: 5000 });
  const stopCalls = [...invokeCalls('native_workbench_interrupt_running'), ...invokeCalls('native_workbench_cancel_pending')];
  expect(stopCalls.some(([, args]) => (args as Record<string, any>)?.jobId === 'job-1')).toBe(true);
  expect(invokeCalls('native_tve_finish_start')).toHaveLength(0);
});
