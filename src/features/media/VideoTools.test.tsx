import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import type { MediaItem } from '../../lib/media';
import { openVideoTool, type AssemblyRequest } from '../../lib/videoTools';
import { VideoTools } from './VideoTools';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => true), convertFileSrc: (p: string) => `asset://${p}` }));

const video = (path: string): MediaItem => ({ name: path.split('/').at(-1)!, path, src: `asset://${path}`, media: 'video' });
const facts: Record<string, object> = {
  '/o/a.mp4': { width: 1280, height: 720, fpsNumerator: 24, seconds: 4, hasAudio: false },
  '/o/b.mp4': { width: 640, height: 360, fpsNumerator: 30, seconds: 2, hasAudio: true },
  '/o/c.mp4': { width: 1280, height: 720, fpsNumerator: 24, seconds: 4, hasAudio: true },
};
let status: Record<string, unknown> | null = null;
let native: Record<string, unknown>;
let agent = '';
const calls = (command: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === command).map(([, a]) => a as Record<string, unknown>);
const actions = () => calls('native_video_update').map(a => a.action as Record<string, unknown>);
beforeEach(() => {
  localStorage.clear();
  localStorage.setItem('deas.locale.v1', 'en');
  status = null; agent = 'Windows NT 10.0';
  vi.spyOn(navigator, 'userAgent', 'get').mockImplementation(() => agent);
  native = { position: 1, duration: 4, width: 2560, height: 720, paused: true, muted: false, volume: 100, fps: 30, compare: { amount: 0.5, zoom: 1 } };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const a = args as Record<string, never>;
    if (command === 'native_tve_finish_inspect') return (a.paths as string[]).map(path => {
      if (!facts[path]) throw 'TVE_FINISH_CLIP';
      return { path, name: path, fpsDenominator: 1, ...facts[path] };
    });
    if (command === 'native_media_list') return { path: '/o', parent: null, truncated: false, entries: ['a', 'b', 'c'].map((n, i) => ({ name: `${n}.mp4`, path: `/o/${n}.mp4`, kind: 'file', symlink: false, media: 'video', size: 1, modified: i })) };
    if (command === 'native_video_update') return (a.action as { kind: string }).kind === 'status' ? native : undefined;
    if (command === 'native_video_assembly_plan') return { width: 2560, height: 720, columns: 2, rows: 1, fps: 30, seconds: 4, sounds: 1 };
    if (command === 'native_video_assembly_status') return status;
    if (command === 'native_video_assembly_start') return status = { id: 'job', state: 'running', progress: 0.25, seconds: 4, path: null, error: null };
    if (command === 'native_video_assembly_preview') return '/cache/still.png';
    return undefined;
  });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.clearAllMocks(); });
const show = (tool: 'compare' | 'assemble', ...paths: string[]) => {
  const ui = render(<I18nProvider><VideoTools/></I18nProvider>);
  act(() => openVideoTool(tool, paths.map(video)));
  return ui;
};

test('nothing opens by itself, and only local videos are taken over once', () => {
  const ui = render(<I18nProvider><VideoTools/></I18nProvider>);
  expect(ui.container.innerHTML).toBe('');
  act(() => openVideoTool('compare', [video('/o/a.mp4'), video('/o/a.mp4'), { name: 'p.png', path: '/o/p.png', src: '', media: 'image' }]));
  expect(screen.getByRole('dialog', { name: 'Compare videos' })).toBeTruthy();
  expect(screen.getByText('Choose two videos to compare them.')).toBeTruthy();
  fireEvent.keyDown(window, { key: 'Escape' });
  expect(screen.queryByRole('dialog')).toBeNull();
});

test('Linux: one native player shows both; view, divider, sound and steps are typed controls', async () => {
  agent = 'X11; Linux x86_64';
  show('compare', '/o/a.mp4', '/o/b.mp4');
  await waitFor(() => expect(calls('native_video_open')).toHaveLength(1));
  expect(calls('native_video_open')[0]).toMatchObject({ source: { path: '/o/a.mp4' }, compare: '/o/b.mp4', repeat: false });
  // A has no sound, so B is heard.
  await waitFor(() => expect(actions()).toContainEqual({ kind: 'sound', from: 'b' }));
  expect(actions()).toContainEqual({ kind: 'compare', mode: 'side', amount: 0.5 });
  expect((screen.getByRole('option', { name: 'A (no sound)' }) as HTMLOptionElement).disabled).toBe(true);
  fireEvent.click(screen.getByRole('button', { name: 'Wipe' }));
  fireEvent.change(screen.getByRole('slider', { name: 'Divider between A and B' }), { target: { value: '0.2' } });
  expect(actions()).toContainEqual({ kind: 'compare', mode: 'wipe', amount: 0.2 });
  await waitFor(() => expect((document.querySelector('[data-compare-play]') as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole('button', { name: 'Play' }));
  fireEvent.click(screen.getByRole('button', { name: 'One frame forward (. or Shift+→)' }));
  fireEvent.change(screen.getByRole('slider', { name: 'Seek video' }), { target: { value: '3' } });
  fireEvent.change(screen.getByRole('combobox', { name: 'Sound' }), { target: { value: 'off' } });
  for (const action of [{ kind: 'pause', paused: false }, { kind: 'step', frames: 1 }, { kind: 'seek', seconds: 3 }, { kind: 'sound', from: 'off' }]) expect(actions()).toContainEqual(action);
  // Different size, rate and length are named; the step counter follows the faster clip.
  expect(screen.getByRole('note').textContent).toMatch(/sizes differ.*30 fps.*Video B is shorter/);
  // The player stays the same through all of this.
  expect(calls('native_video_open')).toHaveLength(1);
  // Repeat needs a new player: it goes on where the old one was, as loud as before.
  fireEvent.change(screen.getByRole('slider', { name: 'Video volume' }), { target: { value: '30' } });
  const before = actions().length;
  fireEvent.click(screen.getByRole('checkbox', { name: 'Repeat' }));
  await waitFor(() => expect(calls('native_video_open')).toHaveLength(2));
  expect(calls('native_video_open')[1]).toMatchObject({ repeat: true, compare: '/o/b.mp4' });
  await waitFor(() => expect(actions().slice(before)).toContainEqual({ kind: 'volume', volume: 30 }));
  expect(actions().slice(before)).toContainEqual({ kind: 'seek', seconds: 1 });
  expect(actions().slice(before)).toContainEqual({ kind: 'sound', from: 'off' });
});

test('Linux: a divider dragged on the picture moves the slider without being sent back', async () => {
  agent = 'X11; Linux x86_64';
  localStorage.setItem('deas.pref.video.compare.mode', '"wipe"');
  show('compare', '/o/a.mp4', '/o/c.mp4');
  await waitFor(() => expect(actions()).toContainEqual({ kind: 'compare', mode: 'wipe', amount: 0.5 }));
  native = { ...native, compare: { amount: 0.8, zoom: 2 } };
  await waitFor(() => expect((screen.getByRole('slider', { name: 'Divider between A and B' }) as HTMLInputElement).value).toBe('0.8'));
  expect(actions().some(a => a.kind === 'compare' && a.amount === 0.8)).toBe(false);
  fireEvent.click(screen.getByRole('button', { name: 'Fit (200 %)' }));
  await waitFor(() => expect(actions()).toContainEqual({ kind: 'compare', mode: 'wipe', amount: 0.8, fit: true }));
});

test('web players: the longer clip leads, the shorter one waits on its last frame, sound comes from one', async () => {
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockImplementation(async function (this: HTMLMediaElement) { Object.defineProperty(this, 'paused', { value: false, configurable: true }); });
  vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(function (this: HTMLMediaElement) { Object.defineProperty(this, 'paused', { value: true, configurable: true }); });
  show('compare', '/o/b.mp4', '/o/c.mp4');
  await waitFor(() => expect(document.querySelectorAll('.wb-compare video')).toHaveLength(2));
  const [short, long] = [...document.querySelectorAll<HTMLVideoElement>('.wb-compare video')];
  Object.defineProperty(short, 'duration', { value: 2, configurable: true });
  Object.defineProperty(long, 'duration', { value: 4, configurable: true });
  await waitFor(() => expect((document.querySelector('[data-compare-play]') as HTMLButtonElement).disabled).toBe(false));
  expect([short.muted, long.muted]).toEqual([false, true]);
  fireEvent.click(screen.getByRole('button', { name: 'Play' }));
  expect(play.mock.contexts).toContain(long);
  expect(play.mock.contexts).toContain(short);
  fireEvent.change(screen.getByRole('slider', { name: 'Seek video' }), { target: { value: '3.5' } });
  expect(long.currentTime).toBe(3.5);
  // Half a frame (30 fps) before its end: the last frame.
  expect(short.currentTime).toBeCloseTo(2 - 0.5 / 30, 5);
  expect(short.paused).toBe(true);
  expect(long.paused).toBe(false);
  fireEvent.change(screen.getByRole('combobox', { name: 'Sound' }), { target: { value: 'b' } });
  expect([short.muted, long.muted]).toEqual([true, false]);
  expect(document.querySelector('.wb-compare')?.getAttribute('data-mode')).toBe('side');
  fireEvent.click(screen.getByRole('button', { name: 'Difference' }));
  expect(document.querySelector('.wb-compare')?.getAttribute('data-mode')).toBe('difference');
  expect(calls('native_video_open')).toHaveLength(0);
});

test('the second video comes from the same folder, and an unreadable one is named', async () => {
  show('compare', '/o/a.mp4');
  const b = screen.getByRole('combobox', { name: 'Video B' });
  await waitFor(() => expect(within(b).getAllByRole('option').map(o => o.textContent)).toEqual(['Choose a video', 'c.mp4', 'b.mp4']));
  fireEvent.change(b, { target: { value: '/o/c.mp4' } });
  await waitFor(() => expect(document.querySelectorAll('.wb-compare video')).toHaveLength(2));
  fireEvent.click(screen.getByRole('button', { name: 'Swap A and B' }));
  await waitFor(() => expect(document.querySelector('.wb-compare video')?.getAttribute('src')).toBe('asset:///o/c.mp4'));
  cleanup();
  show('compare', '/o/a.mp4', '/o/broken.mp4');
  expect((await screen.findByRole('alert')).textContent).toMatch(/cannot be read as a video clip/);
});

test('assembly: request, order, labels, preview, export with progress and Stop', async () => {
  show('assemble', '/o/a.mp4', '/o/b.mp4');
  await screen.findByText('Result: 2560×720, 30 fps, 0:04.0');
  const sent = () => calls('native_video_assembly_plan').at(-1)!.request as AssemblyRequest;
  // Labels are off by default; the first clip with sound is heard.
  expect(sent()).toMatchObject({ layout: 'row', fit: 'contain', sound: { kind: 'clip', index: 1 }, encoder: 'auto', clips: [{ path: '/o/a.mp4', label: '' }, { path: '/o/b.mp4', label: '' }] });
  expect(sent().labels).toBeUndefined();
  fireEvent.click(screen.getByRole('checkbox', { name: 'Labels' }));
  fireEvent.change(screen.getByRole('textbox', { name: 'Label of a.mp4' }), { target: { value: 'CFG 50 %' } });
  fireEvent.click(screen.getByRole('button', { name: 'Move b.mp4 forward' }));
  fireEvent.change(screen.getByRole('combobox', { name: 'Different shapes' }), { target: { value: 'cover' } });
  await waitFor(() => expect(sent()).toMatchObject({ fit: 'cover', labels: { position: 'top-left', size: 6 }, sound: { kind: 'clip', index: 0 }, clips: [{ path: '/o/b.mp4', label: 'b' }, { path: '/o/a.mp4', label: 'CFG 50 %' }] }));
  const enabled = async (name: string) => { const button = screen.getByRole('button', { name }) as HTMLButtonElement; await waitFor(() => expect(button.disabled).toBe(false)); return button; };
  fireEvent.click(await enabled('Preview frame'));
  expect((await screen.findByRole('img')).getAttribute('src')).toBe('asset:///cache/still.png');
  expect(calls('native_video_assembly_preview')[0].at).toBe(2);
  expect(calls('native_video_assembly_start')).toHaveLength(0);
  fireEvent.click(await enabled('Export…'));
  await screen.findByText('Exporting… 25 %');
  fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
  expect(calls('native_video_assembly_cancel')).toEqual([{ id: 'job' }]);
  status = { id: 'job', state: 'succeeded', progress: 1, seconds: 4, path: '/o/out-2.mp4', error: null, encoder: 'libsvtav1' };
  await screen.findByText('Saved /o/out-2.mp4 (libsvtav1)');
});

test('assembly: one video is not enough, a broken one blocks the export and says why, an export is found again', async () => {
  status = { id: 'old', state: 'failed', progress: 0, seconds: 4, path: null, error: 'VIDEO_ASSEMBLY_ENCODER' };
  show('assemble', '/o/a.mp4');
  expect(screen.getByText('Add at least two videos.')).toBeTruthy();
  await screen.findByText('Export failed: This FFmpeg has no AV1 encoder that can be used here.');
  cleanup();
  show('assemble', '/o/a.mp4', '/o/broken.mp4');
  await screen.findByText(/cannot be read as a video clip/);
  expect((screen.getByRole('button', { name: 'Export…' }) as HTMLButtonElement).disabled).toBe(true);
  expect(calls('native_video_assembly_plan')).toHaveLength(0);
});
