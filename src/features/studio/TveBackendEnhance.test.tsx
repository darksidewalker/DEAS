import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { I18nProvider, LOCALE_STORAGE_KEY } from '../../i18n/I18nProvider';
import { TveBackendEnhance } from './TveBackendEnhance';
import { TvePostControls, defaultTve, describeVideoPost, fromVideoPost, isTvePref, migrateRelayDetailDefault, toVideoPost } from './TvePostControls';
import { isVideoPost } from '../../lib/videoIntent';
import { librarySearchEvent } from '../../lib/wizards';
import type { VideoPostInspection } from '../../lib/videoPost';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => true) }));
beforeEach(() => { Object.defineProperty(window, '__TAURI_INTERNALS__', {configurable:true,value:{invoke}}); localStorage.setItem(LOCALE_STORAGE_KEY, 'en'); vi.mocked(isTauri).mockReturnValue(true); });
afterEach(() => { cleanup(); localStorage.clear(); vi.resetAllMocks(); });
const source: VideoPostInspection = { sourceId: 'src-1', name: 'clip.mp4', width: 1280, height: 720, fpsNumerator: 24, fpsDenominator: 1, durationSeconds: 3, pixelFormat: 'yuv420p', fieldOrder: 'progressive', colorTransfer: 'bt709', audioStreams: 1, subtitleStreams: 0, blockers: [], timingVerified: false, processingReady: false };

test.each((['off', 'clean', 'deep', 'stems'] as const).flatMap(mode => (mode === 'stems' ? ['auto', 'cpu', 'cuda'] as const : ['auto'] as const).map(device => ({ mode, device }))))('TVE video processing automatically snapshots $mode / $device with its video stage', async ({ mode, device }) => {
  localStorage.setItem('deas.pref.studio.audioEnhance.tve.device', JSON.stringify(device));
  localStorage.setItem('deas.pref.studio.audioEnhance.tve.mode', JSON.stringify(mode));
  localStorage.setItem('deas.pref.studio.audioEnhance.tve.profile', JSON.stringify(mode === 'deep' ? 'speech' : 'mix'));
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === 'native_audio_enhance_install_status') return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
    if (command === 'native_audio_enhance_capabilities') return { clean: true, deep: true, stems: true, cuda: true };
    if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 4, stopping: false };
    if (command === 'native_video_post_upload') return 'input.mp4';
    if (command === 'native_workbench_run') return { id: 'done', state: 'succeeded', outputs: [], error: null, generationReady: false };
    throw new Error(`unexpected ${command}`);
  });
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>); });
  fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
  await act(async () => { fireEvent.click(document.querySelector('[data-tve-enhance]')!); });
  const call = vi.mocked(invoke).mock.calls.find(([c]) => c === 'native_workbench_run')!;
  const intent = (call[1] as { intent: Record<string, unknown> }).intent;
  expect(intent.videoPost).toEqual({ rtx: { denoise: 'Ultra' } });
  if (mode === 'off') expect(intent).not.toHaveProperty('audioEnhance');
  else expect(intent.audioEnhance).toEqual({ mode, profile: mode === 'deep' ? 'speech' : 'mix', ...(mode === 'stems' ? { device } : {}) });
  expect(invoke).not.toHaveBeenCalledWith('native_audio_enhance_export', expect.anything());
});

test.each(['clean', 'deep', 'stems'] as const)('TVE cannot upload or submit when restored %s engine is missing', async mode => {
  localStorage.setItem('deas.pref.studio.audioEnhance.tve.mode', JSON.stringify(mode));
  localStorage.setItem('deas.pref.studio.audioEnhance.tve.profile', JSON.stringify('speech'));
  vi.mocked(invoke).mockResolvedValue({ clean: false, deep: false, stems: false });
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>); });
  fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', true);
  fireEvent.click(document.querySelector('[data-tve-enhance]')!);
  expect(invoke).not.toHaveBeenCalledWith('native_video_post_upload', expect.anything());
  expect(invoke).not.toHaveBeenCalledWith('native_workbench_run', expect.anything());
});

test.each([
  { pref: { upscaleModel: 'gone.safetensors' }, selector: 'upscaleModel' },
  { pref: { frameGen: true, engine: 'rife', rifeModel: 'gone.safetensors' }, selector: 'rifeModel' },
  { pref: { loop: true, loopBackend: 'rife', loopModel: 'gone.safetensors' }, selector: 'loopModel' },
])('backend-listed missing $selector blocks TVE before upload without changing the selection', async ({ pref, selector }) => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, ...pref }));
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === 'native_recipe_prerequisites') return { allowlist: { nodes: ['UpscaleModelLoader', 'FrameInterpolate', 'DaSiWa_SeamlessLoop'], upscaleModels: [], frameInterpolationModels: [] } };
    if (command === 'native_audio_enhance_capabilities') return { clean: true, deep: false, stems: false };
    return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
  });
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>); });
  await act(async () => { fireEvent.focus(document.querySelector(`[data-tve-post="${selector}"]`)!); });
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', true);
  expect(document.querySelector(`[data-tve-post="${selector}"]`)).toHaveProperty('value', 'gone.safetensors');
  fireEvent.click(document.querySelector('[data-tve-enhance]')!);
  expect(invoke).not.toHaveBeenCalledWith('native_video_post_upload', expect.anything());
  expect(invoke).not.toHaveBeenCalledWith('native_workbench_run', expect.anything());
});

test('backend-listed TVE model remains usable without local header evidence', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, upscaleModel: 'listed.safetensors' }));
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === 'native_recipe_prerequisites') return { allowlist: { nodes: ['UpscaleModelLoader'], upscaleModels: ['listed.safetensors'], frameInterpolationModels: [] } };
    if (command === 'native_audio_enhance_capabilities') return { clean: true, deep: false, stems: false };
    return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
  });
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>); });
  await act(async () => { fireEvent.focus(document.querySelector('[data-tve-post="upscaleModel"]')!); });
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', false);
  expect(vi.mocked(invoke).mock.calls.map(([command]) => command).sort()).toEqual(['native_audio_enhance_capabilities', 'native_audio_enhance_install_status', 'native_recipe_prerequisites']);
});

test.each([
  { frameGen: false, engine: 'rife', rifeModel: 'gone.safetensors' },
  { loop: false, loopBackend: 'rife', loopModel: 'gone.safetensors' },
])('disabled model stages do not block an unrelated denoise stage: %j', async pref => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, ...pref, denoise: true }));
  vi.mocked(invoke).mockResolvedValue({ running: false });
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://a/" source={source}/></I18nProvider>); });
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', false);
  expect(document.querySelector('[data-model-check]')).toBeNull();
});

test.each([null, { nodes: ['UpscaleModelLoader'] }, { nodes: [], upscaleModels: ['listed.safetensors'] }])('a selected TVE model requires current model and loader discovery: %j', async allowlist => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, upscaleModel: 'listed.safetensors' }));
  vi.mocked(invoke).mockResolvedValue({ allowlist, running: false });
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://a/" source={source}/></I18nProvider>); });
  if (allowlist) await act(async () => { fireEvent.focus(document.querySelector('[data-tve-post="upscaleModel"]')!); });
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', true);
  fireEvent.click(document.querySelector('[data-tve-enhance]')!);
  expect(invoke).not.toHaveBeenCalledWith('native_video_post_upload', expect.anything());
  expect(invoke).not.toHaveBeenCalledWith('native_workbench_run', expect.anything());
});

test.each([true, false])('endpoint B can discover while A is pending and ignores A late completion (A first=%s)', async aFirst => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, upscaleModel: 'b.safetensors' }));
  const pending: Record<string, (value: unknown) => void> = {};
  vi.mocked(invoke).mockImplementation((command, args) => command === 'native_recipe_prerequisites'
    ? new Promise(resolve => { pending[(args as {baseUrl: string}).baseUrl] = resolve; })
    : Promise.resolve({ running: false }));
  const view = render(<I18nProvider><TveBackendEnhance endpoint="http://a/" source={source}/></I18nProvider>);
  await act(async () => { fireEvent.focus(document.querySelector('[data-tve-post="upscaleModel"]')!); });
  view.rerender(<I18nProvider><TveBackendEnhance endpoint="http://b/" source={source}/></I18nProvider>);
  await act(async () => { fireEvent.focus(document.querySelector('[data-tve-post="upscaleModel"]')!); });
  expect(Object.keys(pending)).toEqual(['http://a/', 'http://b/']);
  const finishA = () => pending['http://a/']({ allowlist: { nodes: [], upscaleModels: ['a.safetensors'] } });
  const finishB = () => pending['http://b/']({ allowlist: { nodes: ['UpscaleModelLoader'], upscaleModels: ['b.safetensors'] } });
  if (aFirst) {
    await act(async () => { finishA(); });
    expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', true);
    await act(async () => { fireEvent.focus(document.querySelector('[data-tve-post="upscaleModel"]')!); });
    expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === 'native_recipe_prerequisites')).toHaveLength(2);
    await act(async () => { finishB(); });
  } else {
    await act(async () => { finishB(); });
    await act(async () => { finishA(); });
  }
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', false);
  expect(document.querySelector('[data-tve-post="upscaleModel"]')?.textContent).not.toContain('a.safetensors');
});

test('controls round-trip through the intent block and omit disabled stages', () => {
  expect(toVideoPost(defaultTve)).toBeUndefined();
  const pref = { ...defaultTve, denoise: true, denoiseQuality: 'High' as const, frameGen: true, engine: 'rtx' as const, multiplier: 3, mode: 'LOW' as const };
  const post = toVideoPost(pref)!;
  expect(post).toEqual({ rtx: { denoise: 'High' }, frameGeneration: { engine: 'rtx', multiplier: 3, mode: 'LOW' } });
  expect(fromVideoPost(post)).toEqual(pref);
  expect(fromVideoPost(undefined)).toEqual(defaultTve);
  expect(describeVideoPost(post)).toBe('Denoise High → RTX FrameGen LOW ×3');
});

test('RTX memory options reach the intent only when a stage is selected', () => {
  const upscale = { mode: 'VSR', quality: 'Ultra', scale: 2 };
  const pref = { ...defaultTve, rtxUpscale: true, chunkFrames: 8, diskOutput: 'auto' as const, frameGen: true, engine: 'rtx' as const };
  const post = toVideoPost(pref)!;
  expect(post).toEqual({ rtx: { upscale, chunkFrames: 8 }, diskOutput: 'auto', frameGeneration: { engine: 'rtx', multiplier: 2, mode: 'HIGH' } });
  expect(fromVideoPost(post)).toEqual(pref);
  // 0.3.91's "Always" and a preference that knew only the legacy boolean are Automatic: the node resolves them identically.
  expect(toVideoPost({ ...defaultTve, rtxUpscale: true, diskOutput: 'always' as const, useMmap: true })).toEqual({ rtx: { upscale }, diskOutput: 'auto' });
  expect(toVideoPost({ ...defaultTve, rtxUpscale: true, diskOutput: undefined, useMmap: true })).toEqual({ rtx: { upscale }, diskOutput: 'auto' });
  expect(fromVideoPost({ rtx: { upscale } as never, diskOutput: 'always', useMmap: true })).toMatchObject({ diskOutput: 'auto', useMmap: false });
  expect(fromVideoPost({ rtx: { upscale } as never, useMmap: true })).toMatchObject({ diskOutput: 'auto', useMmap: false });
  // Node default chunk size and no RTX stage leave the intent unchanged.
  expect(toVideoPost({ ...defaultTve, rtxUpscale: true })).toEqual({ rtx: { upscale } });
  expect(toVideoPost({ ...defaultTve, diskOutput: 'auto', frameGen: true, engine: 'rife' as const, rifeModel: 'rife.safetensors' })).toEqual({ frameGeneration: { engine: 'rife', multiplier: 2, model: 'rife.safetensors' } });
});

test('a preference saved before the RTX memory controls keeps its defaults', () => {
  const legacy = { upscaleModel: '', denoise: true, denoiseQuality: 'High', deblur: false, deblurQuality: 'Ultra', rtxUpscale: false, rtxMode: 'VSR', rtxQuality: 'Ultra', rtxScale: 2, frameGen: false, engine: 'rtx', multiplier: 2, mode: 'HIGH', rifeModel: '' };
  expect(isTvePref(legacy)).toBe(true);
  expect(toVideoPost(legacy as Parameters<typeof toVideoPost>[0])).toEqual({ rtx: { denoise: 'High' } });
});

test('a TVE job announces itself to the Studio queue and shows its running progress', async () => {
  vi.useFakeTimers();
  const job = { id: 'j2', baseUrl: 'http://127.0.0.1:7801/', promptId: 'p', outputs: [], error: null, generationReady: false };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'native_audio_enhance_install_status') return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
    if (command === 'native_recipe_prerequisites') return { baseUrl: 'http://127.0.0.1:7801/', recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, allowlist: { nodes: ['DaSiWa_RTX_UpscalerRefiner'], checkpoints: [], loras: [], images: [], samplers: [], schedulers: [], upscaleModels: [] }, missingNodes: [], generationReady: false };
    if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 4, stopping: false };
    if (command === 'native_video_post_upload') return 'deas-input-1.mp4';
    if (command === 'native_workbench_run') return { ...job, state: 'queued' };
    if (command === 'native_workbench_poll') return { jobs: [{ ...job, state: 'running', progress: { value: 900, max: 7199 } }], preparing: 0, capacity: 1, stopAvailable: true, admissionEpoch: 4, stopping: false };
    throw new Error(`unexpected ${command}`);
  });
  const announced = vi.fn();
  window.addEventListener('deas:workbench-admitted', announced);
  render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>);
  fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
  await act(async () => { fireEvent.click(document.querySelector('[data-tve-enhance]')!); });
  expect(announced).toHaveBeenCalledOnce();
  await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
  expect(document.querySelector('[data-tve-enhance-job]')?.getAttribute('data-state')).toBe('running');
  expect(document.querySelector('[data-tve-progress] progress')?.getAttribute('value')).toBe('900');
  expect(document.querySelector('[data-tve-progress]')?.textContent).toContain('900/7199');
  window.removeEventListener('deas:workbench-admitted', announced);
  vi.useRealTimers();
});

// Issue #92: the video stage finishing does not finish the job; the audio stage keeps running on the
// native side. The panel must say so and show the media it has processed, not the finished frame count.
test('the TVE panel names the running audio stage instead of the finished video progress', async () => {
  vi.useFakeTimers();
  const job = { id: 'j9', baseUrl: 'http://127.0.0.1:7801/', promptId: 'p', outputs: [], error: null, generationReady: false };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'native_audio_enhance_install_status') return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
    if (command === 'native_recipe_prerequisites') return { baseUrl: 'http://127.0.0.1:7801/', recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, allowlist: { nodes: ['DaSiWa_RTX_UpscalerRefiner'], checkpoints: [], loras: [], images: [], samplers: [], schedulers: [], upscaleModels: [] }, missingNodes: [], generationReady: false };
    if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 4, stopping: false };
    if (command === 'native_video_post_upload') return 'deas-input-1.mp4';
    if (command === 'native_workbench_run') return { ...job, state: 'queued' };
    if (command === 'native_workbench_poll') return { jobs: [{ ...job, state: 'running', phase: 'audio', postStage: { kind: 'audio', mode: 'stems', profile: 'mix', device: 'cpu' }, progress: { value: 12000, max: 40000 }, progressUnit: 'milliseconds' }], preparing: 0, capacity: 1, stopAvailable: true, admissionEpoch: 4, stopping: false };
    throw new Error(`unexpected ${command}`);
  });
  render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>);
  fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
  await act(async () => { fireEvent.click(document.querySelector('[data-tve-enhance]')!); });
  await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
  expect(document.querySelector('[data-tve-enhance-job]')?.getAttribute('data-state')).toBe('running');
  expect(document.querySelector('[data-tve-stage]')?.textContent).toContain('Enhancing audio (Stems)');
  expect(document.querySelector('[data-tve-progress]')?.textContent).toContain('12 sec / 40 sec');
  vi.useRealTimers();
});

test('the TVE panel keeps following its job after one unclear answer, and stops when the job is gone', async () => {
  vi.useFakeTimers();
  try {
    const job = { id: 'j3', baseUrl: 'http://127.0.0.1:7801/', promptId: 'p', outputs: [], error: null, generationReady: false };
    const answers = [[{ ...job, state: 'unknown' }], [{ ...job, state: 'running' }], []];
    let polls = 0;
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === 'native_audio_enhance_install_status') return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
      if (command === 'native_recipe_prerequisites') return { baseUrl: 'http://127.0.0.1:7801/', recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, allowlist: { nodes: ['DaSiWa_RTX_UpscalerRefiner'], checkpoints: [], loras: [], images: [], samplers: [], schedulers: [], upscaleModels: [] }, missingNodes: [], generationReady: false };
      if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 4, stopping: false };
      if (command === 'native_video_post_upload') return 'deas-input-1.mp4';
      if (command === 'native_workbench_run') return { ...job, state: 'queued' };
      if (command === 'native_workbench_poll') return { jobs: answers[Math.min(polls++, 2)], preparing: 0, capacity: 1, stopAvailable: true, admissionEpoch: 4, stopping: false };
      throw new Error(`unexpected ${command}`);
    });
    render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>);
    const state = () => document.querySelector('[data-tve-enhance-job]')?.getAttribute('data-state');
    fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
    await act(async () => { fireEvent.click(document.querySelector('[data-tve-enhance]')!); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
    expect(state()).toBe('unknown');
    await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
    expect(state()).toBe('running');
    await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
    expect(state()).toBe('unknown');
    const asked = polls;
    await act(async () => { await vi.advanceTimersByTimeAsync(6000); });
    expect(polls).toBe(asked);
  } finally { vi.useRealTimers(); }
});

test('the TVE panel polls its own job and shows the backend failure', async () => {
  vi.useFakeTimers();
  const job = { id: 'j1', baseUrl: 'http://127.0.0.1:7801/', promptId: 'p', outputs: [], error: null, generationReady: false };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'native_audio_enhance_install_status') return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
    if (command === 'native_recipe_prerequisites') return { baseUrl: 'http://127.0.0.1:7801/', recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, allowlist: { nodes: ['DaSiWa_RTX_UpscalerRefiner'], checkpoints: [], loras: [], images: [], samplers: [], schedulers: [], upscaleModels: [] }, missingNodes: [], generationReady: false };
    if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 4, stopping: false };
    if (command === 'native_video_post_upload') return 'deas-input-1.mp4';
    if (command === 'native_workbench_run') return { ...job, state: 'queued' };
    if (command === 'native_workbench_poll') return { jobs: [{ ...job, state: 'failed', error: 'RTX output requires 22.91 GiB; available RAM=14.50 GiB' }], preparing: 0, capacity: 1, stopAvailable: true, admissionEpoch: 4, stopping: false };
    throw new Error(`unexpected ${command}`);
  });
  render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>);
  fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
  await act(async () => { fireEvent.click(document.querySelector('[data-tve-enhance]')!); });
  expect(document.querySelector('[data-tve-enhance-job]')?.getAttribute('data-state')).toBe('queued');
  await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
  expect(document.querySelector('[data-tve-enhance-job]')?.getAttribute('data-state')).toBe('failed');
  expect(screen.getByText(/RTX output requires 22\.91 GiB/)).toBeTruthy();
  vi.useRealTimers();
});

test.each([false, true])('audio targets the completed TVE product (paired=%s), but a newly selected source never reuses the old job', async paired => {
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === 'native_audio_enhance_install_status') return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
    if (command === 'native_audio_enhance_capabilities') return { clean: true, deep: false, stems: false };
    if (command === 'native_audio_enhance_export') return null;
    if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 4, stopping: false };
    if (command === 'native_video_post_upload') return 'input.mp4';
    if (command === 'native_workbench_run') return { id: 'completed', state: 'succeeded', outputs: [...(paired ? [{ filename: 'baseline.mkv', subfolder: '', type: 'output', role: 'original' }] : []), { filename: 'enhanced.mkv', subfolder: '', type: 'output', ...(paired ? { role: 'processed' } : {}) }], error: null, generationReady: false };
    throw new Error(`unexpected ${command}`);
  });
  const view = render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>);
  fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
  await act(async () => { fireEvent.click(document.querySelector('[data-tve-enhance]')!); });
  await act(async () => { fireEvent.focus(document.querySelector('[data-audio-enhance-mode]')!); });
  fireEvent.change(document.querySelector('[data-audio-enhance-mode]')!, { target: { value: 'clean' } });
  await act(async () => { fireEvent.click(document.querySelector('[data-audio-enhance-run]')!); });
  expect(invoke).toHaveBeenCalledWith('native_audio_enhance_export', { request: expect.objectContaining({ jobId: 'completed', index: paired ? 1 : 0 }) });
  expect(document.querySelector('[data-audio-enhance-source]')?.textContent).toBe('enhanced.mkv');
  view.rerender(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={{ ...source, sourceId: 'new-source', name: 'new.mp4' }}/></I18nProvider>);
  await act(async () => { fireEvent.click(document.querySelector('[data-audio-enhance-run]')!); });
  expect(invoke).toHaveBeenLastCalledWith('native_audio_enhance_export', { request: expect.objectContaining({ sourceId: 'new-source' }) });
  expect(document.querySelector('[data-audio-enhance-source]')?.textContent).toBe('new.mp4');
});

test('enhance uploads the retained source natively and submits a video-enhance job to the shared session', async () => {
  const calls: [string, unknown][] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_audio_enhance_install_status') return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
    calls.push([command, args]);
    if (command === 'native_recipe_prerequisites') return { baseUrl: 'http://127.0.0.1:7801/', recipeId: 'checkpoint-text-to-image-diagnostic', version: 1, allowlist: { nodes: ['DaSiWa_RTX_UpscalerRefiner'], checkpoints: [], loras: [], images: [], samplers: [], schedulers: [], upscaleModels: ['2x.safetensors'] }, missingNodes: [], generationReady: false };
    if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 4, stopping: false };
    if (command === 'native_video_post_upload') return 'deas-input-1.mp4';
    if (command === 'native_workbench_run') return { id: 'j1', baseUrl: 'http://127.0.0.1:7801/', promptId: 'p', state: 'queued', outputs: [], error: null, generationReady: false };
    throw new Error(`unexpected ${command}`);
  });
  render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>);
  const run = document.querySelector('[data-tve-enhance]') as HTMLButtonElement;
  expect(run.disabled).toBe(true);
  expect(screen.getByText('Enable at least one TVE stage.')).toBeTruthy();
  fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
  expect(run.disabled).toBe(false);
  fireEvent.change(document.querySelector('[data-tve-output="codec"]')!, { target: { value: 'AV1' } });
  await act(async () => { fireEvent.click(run); });
  const submitted = calls.find(([c]) => c === 'native_workbench_run')![1] as { baseUrl: string; intent: Record<string, unknown>; admissionEpoch: number };
  expect(calls.find(([c]) => c === 'native_video_post_upload')![1]).toEqual({ baseUrl: 'http://127.0.0.1:7801/', sourceId: 'src-1' });
  expect(submitted.admissionEpoch).toBe(4);
  expect(submitted.intent).toMatchObject({ recipeId: 'video-enhance', version: 1, sourceVideo: 'deas-input-1.mp4', frameRate: 24, videoPost: { rtx: { denoise: 'Ultra' } }, output: { codec: 'AV1', container: 'Auto' } });
  expect(submitted.intent).not.toHaveProperty('outputPrefix');
  expect(document.querySelector('[data-tve-enhance-job]')?.getAttribute('data-state')).toBe('queued');
});

const relayAllow = { nodes: ['RelayVSRConditioning', 'VSRDecode', 'UNETLoader', 'VAELoader', 'KSampler', 'UpscaleModelLoader', 'DaSiWa_RTX_UpscalerRefiner', 'DaSiWa_RelayVSRMemorySaver'], checkpoints: [], samplers: [], schedulers: [], upscaleModels: ['2x.safetensors'],
  diffusionModels: ['wan.safetensors', 'relayvsr_x2.safetensors', 'relayvsr_x4.safetensors'], vaes: ['wan_vae.safetensors', 'flash_x2.safetensors', 'flash_x4.safetensors'],
  relayVsr: { models: [{ name: 'relayvsr_x2.safetensors', scale: 2 }, { name: 'relayvsr_x4.safetensors', scale: 4 }], vaes: [{ name: 'flash_x2.safetensors', scale: 2 }, { name: 'flash_x4.safetensors', scale: 4 }] } };
const relayBackend = (allowlist: Record<string, unknown>, calls: [string, unknown][] = []) => vi.mocked(invoke).mockImplementation(async (command, args) => {
  calls.push([command, args]);
  if (command === 'native_recipe_prerequisites') return { allowlist };
  if (command === 'native_audio_enhance_capabilities') return { clean: true, deep: false, stems: false };
  if (command === 'native_workbench_current') return { jobs: [], preparing: 0, capacity: 1, stopAvailable: false, admissionEpoch: 2, stopping: false };
  if (command === 'native_video_post_upload') return 'deas-input-1.mp4';
  if (command === 'native_workbench_run') return { id: 'r1', baseUrl: 'http://127.0.0.1:7801/', promptId: 'p', state: 'queued', outputs: [], error: null, generationReady: false };
  return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
});

test('RelayVSR round-trips through the intent block and omits the default detail', () => {
  const pref = { ...defaultTve, relayVsr: true, relayScale: 4, relayModel: 'm4.safetensors', relayVae: 'v4.safetensors', relayDetail: 0.7, deblur: true };
  const post = toVideoPost(pref)!;
  expect(post).toEqual({ relayVsr: { scale: 4, model: 'm4.safetensors', vae: 'v4.safetensors', detail: 0.7 }, rtx: { deblur: 'Ultra' } });
  expect(fromVideoPost(post)).toEqual(pref);
  expect(describeVideoPost(post)).toBe('RelayVSR ×4 m4.safetensors + v4.safetensors detail 0.7 → Deblur Ultra');
  expect(toVideoPost({ ...pref, relayDetail: 1, deblur: false })).toEqual({ relayVsr: { scale: 4, model: 'm4.safetensors', vae: 'v4.safetensors' } });
  // Off leaves an untouched intent byte-identical.
  expect(toVideoPost({ ...defaultTve, relayModel: 'm4.safetensors' })).toBeUndefined();
});

test('RelayVSR detail starts at 0.75; a stored former default moves once, a later 1 and old history stay 1', () => {
  const files = { relayVsr: true, relayModel: 'm.safetensors', relayVae: 'v.safetensors' };
  expect(toVideoPost({ ...defaultTve, ...files })!.relayVsr!.detail).toBe(0.75);
  // An intent without the field ran at 1.
  expect(fromVideoPost({ relayVsr: { scale: 2, model: 'm.safetensors', vae: 'v.safetensors' } }).relayDetail).toBe(1);
  expect(fromVideoPost({ rtx: { denoise: 'High' } }).relayDetail).toBe(0.75);
  const keys = ['deas.pref.studio.run.tve', 'deas.pref.studio.tve.post'];
  const detail = (key: string) => JSON.parse(localStorage.getItem(key)!).relayDetail;
  localStorage.setItem(keys[0], JSON.stringify({ ...defaultTve, relayDetail: 1, deblur: true }));
  localStorage.setItem(keys[1], JSON.stringify({ ...defaultTve, relayDetail: 0.5 }));
  migrateRelayDetailDefault();
  expect(keys.map(detail)).toEqual([0.75, 0.5]);
  expect(JSON.parse(localStorage.getItem(keys[0])!).deblur).toBe(true);
  localStorage.setItem(keys[0], JSON.stringify({ ...defaultTve, relayDetail: 1 }));
  migrateRelayDetailDefault();
  expect(detail(keys[0])).toBe(1);
});

test('the RelayVSR memory saver defaults on, turns off explicitly and degrades on older packs', () => {
  const pref = { ...defaultTve, relayVsr: true, relayModel: 'm2.safetensors', relayVae: 'v2.safetensors' };
  // ON is the default: the intent does not carry it.
  expect(toVideoPost(pref)).toEqual({ relayVsr: { scale: 2, model: 'm2.safetensors', vae: 'v2.safetensors', detail: 0.75 } });
  // Off is explicit in the intent.
  expect(toVideoPost({ ...pref, relayMemorySaver: false })!.relayVsr).toMatchObject({ memorySaver: false });
  // An older node pack forces it off even when the preference says on.
  expect(toVideoPost(pref, { relayMemorySaverAvailable: false })!.relayVsr).toMatchObject({ memorySaver: false });
  // Round-trip from an intent that carries the flag.
  const post = { relayVsr: { scale: 2 as const, model: 'm2.safetensors', vae: 'v2.safetensors', memorySaver: false } };
  expect(fromVideoPost(post).relayMemorySaver).toBe(false);
  expect(describeVideoPost(post)).toContain('saver off');
  expect(isVideoPost(post)).toBe(true);
  expect(isVideoPost({ relayVsr: { scale: 2, model: 'm', vae: 'v', memorySaver: 'yes' } })).toBe(false);
  // The switch renders in the RelayVSR card, checked by default (absent pref field = on).
  const { unmount } = render(<I18nProvider><TvePostControls value={{ ...defaultTve, relayVsr: true }} onChange={() => undefined} allow={relayAllow as never} section="relayVsr"/></I18nProvider>);
  const saver = document.querySelector('[data-tve-post="relayMemorySaver"]') as HTMLInputElement;
  expect(saver).toHaveProperty('checked', true);
  expect(saver.disabled).toBe(false);
  unmount();
  // Without the pack node the switch greys out and names the upgrade.
  const { unmount: unmount2 } = render(<I18nProvider><TvePostControls value={{ ...defaultTve, relayVsr: true }} onChange={() => undefined} allow={{ ...relayAllow, nodes: ['RelayVSRConditioning', 'VSRDecode', 'UNETLoader', 'VAELoader'] } as never} section="relayVsr"/></I18nProvider>);
  const oldPack = document.querySelector('[data-tve-post="relayMemorySaver"]') as HTMLInputElement;
  expect(oldPack.disabled).toBe(true);
  expect(document.querySelector('[data-tve-post="relayVsr"]')!.textContent).toContain('DaSiWa_RelayVSRMemorySaver');
  unmount2();
});

test('enabling RelayVSR picks header-identified files of the chosen scale, clears the other upscalers and submits', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, upscaleModel: '2x.safetensors', rtxUpscale: true }));
  const calls: [string, unknown][] = [];
  relayBackend(relayAllow, calls);
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>); });
  await act(async () => { fireEvent.pointerDown(document.querySelector('[data-tve-post="relayVsrEnabled"]')!); });
  fireEvent.click(document.querySelector('[data-tve-post="relayVsrEnabled"]')!);
  expect(document.querySelector('[data-tve-post="upscaleModel"]')).toHaveProperty('value', '');
  expect(document.querySelector('[data-tve-post="rtxUpscale"]')).toHaveProperty('checked', false);
  expect(document.querySelector('[data-tve-post="relayModel"]')).toHaveProperty('value', 'relayvsr_x2.safetensors');
  expect(document.querySelector('[data-tve-post="relayVae"]')).toHaveProperty('value', 'flash_x2.safetensors');
  // Only files of the selected scale are offered; Wan files never appear.
  expect([...document.querySelectorAll('[data-tve-post="relayModel"] option')].map(o => o.getAttribute('value'))).toEqual(['relayvsr_x2.safetensors']);
  fireEvent.change(document.querySelector('[data-tve-post="relayScale"]')!, { target: { value: '4' } });
  expect(document.querySelector('[data-tve-post="relayModel"]')).toHaveProperty('value', 'relayvsr_x4.safetensors');
  expect(document.querySelector('[data-tve-post="relayVae"]')).toHaveProperty('value', 'flash_x4.safetensors');
  const run = document.querySelector('[data-tve-enhance]') as HTMLButtonElement;
  expect(run.disabled).toBe(false);
  await act(async () => { fireEvent.click(run); });
  const submitted = calls.find(([c]) => c === 'native_workbench_run')![1] as { intent: Record<string, unknown> };
  expect(submitted.intent.videoPost).toEqual({ relayVsr: { scale: 4, model: 'relayvsr_x4.safetensors', vae: 'flash_x4.safetensors', detail: 0.75 } });
});

test.each([
  { name: 'missing core nodes', allow: { ...relayAllow, nodes: ['UNETLoader', 'VAELoader'] }, pref: { relayModel: 'relayvsr_x2.safetensors', relayVae: 'flash_x2.safetensors' }, text: 'core RelayVSRConditioning' },
  { name: 'an upscaler conflict', allow: relayAllow, pref: { relayModel: 'relayvsr_x2.safetensors', relayVae: 'flash_x2.safetensors', upscaleModel: '2x.safetensors' }, text: 'turn those off' },
  { name: 'no decoder', allow: relayAllow, pref: { relayModel: 'relayvsr_x2.safetensors', relayVae: '' }, text: 'Flash decoder of this scale' },
])('RelayVSR with $name blocks TVE before upload', async ({ allow, pref, text }) => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, relayVsr: true, ...pref }));
  relayBackend(allow);
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>); });
  await act(async () => { fireEvent.focus(document.querySelector('[data-tve-post="relayModel"]')!); });
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', true);
  expect(document.querySelector('[data-tve-backend]')!.textContent).toContain(text);
  fireEvent.click(document.querySelector('[data-tve-enhance]')!);
  expect(invoke).not.toHaveBeenCalledWith('native_video_post_upload', expect.anything());
});

test('the RTX disk tier is Off or Automatic on every node pack', () => {
  // Issue #86: native compiles Automatic as use_mmap for a pack without disk_output, so nothing is gated in the UI.
  const allow = { nodes: ['DaSiWa_RTX_UpscalerRefiner', 'DaSiWa_RTX_FrameGeneration'], rtxDiskOutput: false };
  const changes: unknown[] = [];
  const { unmount } = render(<I18nProvider><TvePostControls value={{ ...defaultTve, rtxUpscale: true }} onChange={v => changes.push(v)} allow={allow as never}/></I18nProvider>);
  const older = document.querySelector<HTMLSelectElement>('[data-tve-post="diskOutput"]')!;
  expect(older.value).toBe('off');
  expect(Array.from(older.options).map(o => [o.value, o.disabled])).toEqual([['off', false], ['auto', false]]);
  fireEvent.change(older, { target: { value: 'auto' } });
  expect(changes.at(-1)).toMatchObject({ diskOutput: 'auto', useMmap: false });
  unmount();
  // A 0.3.91 preference saved with "Always" shows as Automatic.
  render(<I18nProvider><TvePostControls value={{ ...defaultTve, rtxUpscale: true, diskOutput: 'always', useMmap: true }} onChange={() => undefined} allow={{ ...allow, rtxDiskOutput: true } as never}/></I18nProvider>);
  expect(document.querySelector<HTMLSelectElement>('[data-tve-post="diskOutput"]')!.value).toBe('auto');
});

test('a missing RelayVSR file of the chosen scale offers its download: the host dialog, else the Library search', () => {
  const allow = { ...relayAllow, relayVsr: { models: [{ name: 'relayvsr_x2.safetensors', scale: 2 }], vaes: [{ name: 'flash_x2.safetensors', scale: 2 }] } };
  const value = { ...defaultTve, relayVsr: true, relayScale: 4 };
  const asked: unknown[] = [];
  const { unmount } = render(<I18nProvider><TvePostControls value={value} onChange={() => undefined} allow={allow as never} onRelayDownload={d => asked.push(d)}/></I18nProvider>);
  fireEvent.click(document.querySelector('[data-tve-post="relayDownload-models"]')!);
  fireEvent.click(document.querySelector('[data-tve-post="relayDownload-vaes"]')!);
  expect(asked).toEqual([
    { kind: 'models', scale: 4, entry: 'comfy-org-relayvsr-models', target: 'diffusion_models', file: 'relayvsr_x4_int8_convrot.safetensors' },
    { kind: 'vaes', scale: 4, entry: 'comfy-org-relayvsr-vae', target: 'vae', file: 'relayvsr_flash_vae_x4_fp32.safetensors' },
  ]);
  unmount();
  // Files present at ×2: no download buttons.
  const present = render(<I18nProvider><TvePostControls value={{ ...value, relayScale: 2 }} onChange={() => undefined} allow={allow as never}/></I18nProvider>);
  expect(document.querySelector('[data-tve-post^="relayDownload"]')).toBeNull();
  present.unmount();
  const searches: unknown[] = [];
  const listen = (e: Event) => searches.push((e as CustomEvent).detail);
  window.addEventListener(librarySearchEvent, listen);
  render(<I18nProvider><TvePostControls value={value} onChange={() => undefined} allow={allow as never}/></I18nProvider>);
  fireEvent.click(document.querySelector('[data-tve-post="relayDownload-models"]')!);
  window.removeEventListener(librarySearchEvent, listen);
  expect(searches).toEqual(['RelayVSR']);
});

test('streamed TVE RelayVSR needs the updated stream saver; with an RTX stage the whole-clip path runs without it', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, relayVsr: true, relayModel: 'relayvsr_x2.safetensors', relayVae: 'flash_x2.safetensors' }));
  relayBackend({ ...relayAllow, relayVsrStream: false });
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>); });
  await act(async () => { fireEvent.focus(document.querySelector('[data-tve-post="relayModel"]')!); });
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', true);
  expect(document.querySelector('[data-tve-relay-blocked]')!.textContent).toContain('restart the backend');
  fireEvent.click(document.querySelector('[data-tve-post="deblur"]')!);
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', false);
  expect(document.querySelector('[data-tve-relay-blocked]')).toBeNull();
});

const rtxNodes = ['DaSiWa_RTX_UpscalerRefiner', 'DaSiWa_RTX_FrameGeneration', 'DaSiWa_SeamlessLoop', 'FrameInterpolate'];
test('a backend installed for another card than NVIDIA does not offer RTX although its nodes are listed', () => {
  const allow = { nodes: rtxNodes, rtxHardware: false, frameInterpolationModels: ['rife.safetensors'] } as never;
  const changes: ReturnType<typeof fromVideoPost>[] = [];
  const view = render(<I18nProvider><TvePostControls value={defaultTve} onChange={v => changes.push(v)} allow={allow}/></I18nProvider>);
  expect(document.querySelector('[data-tve-post="denoise"]')).toBeNull();
  expect(document.querySelector('[data-tve-post="rtxUnavailable"]')!.textContent).toContain('needs an NVIDIA graphics card');
  fireEvent.click(document.querySelector('[data-tve-post="frameGenEnabled"]')!);
  expect(changes.at(-1)).toMatchObject({ frameGen: true, engine: 'rife' });
  view.rerender(<I18nProvider><TvePostControls value={{ ...defaultTve, frameGen: true, engine: 'rife', loop: true }} onChange={() => undefined} allow={allow}/></I18nProvider>);
  for (const key of ['engine', 'loopBackend']) expect([...document.querySelectorAll(`[data-tve-post="${key}"] option`)].map(o => (o as HTMLOptionElement).value)).toEqual(['rife']);
  // A stage remembered from an NVIDIA card can only be switched off.
  view.rerender(<I18nProvider><TvePostControls value={{ ...defaultTve, denoise: true }} onChange={v => changes.push(v)} allow={allow}/></I18nProvider>);
  expect(document.querySelector('[data-tve-post="deblur"]')).toHaveProperty('disabled', true);
  fireEvent.click(document.querySelector('[data-tve-post="denoise"]')!);
  expect(changes.at(-1)).toMatchObject({ denoise: false });
  // The same nodes on an NVIDIA plan, or without a statement about the card, stay offered.
  for (const rtxHardware of [true, undefined]) {
    view.rerender(<I18nProvider><TvePostControls value={defaultTve} onChange={() => undefined} allow={{ nodes: rtxNodes, rtxHardware } as never}/></I18nProvider>);
    expect(document.querySelector('[data-tve-post="denoise"]')).toHaveProperty('disabled', false);
    expect(document.querySelector('[data-tve-post="rtxUnavailable"]')).toBeNull();
  }
});
test('a remembered RTX stage blocks the TVE run on another card and says so', async () => {
  localStorage.setItem('deas.pref.studio.tve.post', JSON.stringify({ ...defaultTve, rtxUpscale: true }));
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === 'native_recipe_prerequisites') return { baseUrl: 'http://127.0.0.1:7801/', allowlist: { nodes: rtxNodes, checkpoints: [], samplers: [], schedulers: [], rtxHardware: false }, resources: [], warnings: [] };
    if (command === 'native_audio_enhance_install_status') return { running: false, mode: '', stage: '', downloaded: 0, total: 0 };
    return { clean: true, deep: true, stems: true, cuda: true };
  });
  await act(async () => { render(<I18nProvider><TveBackendEnhance endpoint="http://127.0.0.1:7801/" source={source}/></I18nProvider>); });
  await act(async () => { fireEvent.focus(document.querySelector('[data-tve-post="upscaleModel"]')!); });
  expect(document.querySelector('[data-tve-rtx-blocked]')).not.toBeNull();
  expect(document.querySelector('[data-tve-enhance]')).toHaveProperty('disabled', true);
});
