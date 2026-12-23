import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import type { MediaItem } from '../../lib/media';
import type { MediaAction } from '../media/MediaLibrary';
import { StepVideo } from './StepVideo';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => true), convertFileSrc: (p: string) => p }));
// No native description for the copied frame here: frameToInput falls back to the plain item it builds from the copy path.
vi.mock('../../lib/media', async (orig) => ({ ...(await orig<typeof import('../../lib/media')>()), describeMedia: vi.fn(async () => []) }));

beforeEach(() => {
  localStorage.setItem('deas.locale.v1', 'en');
  // Frame rates are cached per path in a module Map, so every test uses its own video path.
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === 'native_tve_finish_inspect') return [{ fpsNumerator: 24, fpsDenominator: 1 }];
    if (command === 'native_analysis_frame') return '/cache/frames/f.png';
    if (command === 'native_media_copy_in') return '/in/frame.png';
    return undefined;
  });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.clearAllMocks(); });

test('the send row offers the actions for the frame on screen and sends that exact frame into Input', async () => {
  const onClick = vi.fn();
  const frameActions = vi.fn((item: MediaItem) => [{ label: 'Use first frame', onClick }]);
  const ui = render(<I18nProvider><StepVideo path="/s/send.mp4" src="asset://send.mp4" label="Send clip" frameActions={frameActions}/></I18nProvider>);
  const forward = screen.getByRole('button', { name: 'One frame forward (. or Shift+→)' }) as HTMLButtonElement;
  await waitFor(() => expect(forward.disabled).toBe(false));
  const video = ui.container.querySelector('video')!;
  Object.defineProperty(video, 'duration', { value: 10, configurable: true });
  fireEvent.loadedMetadata(video);
  video.currentTime = 2.5;
  fireEvent.timeUpdate(video);
  // 2.5 s at 24 fps is frame 60 (0-based), shown 1-based as 61.
  expect(await screen.findByRole('group', { name: 'Use frame 61:' })).toBeTruthy();
  const send = screen.getByRole('button', { name: 'Use first frame' });
  expect(send.getAttribute('data-frame-send')).toBe('0');
  fireEvent.click(send);
  await waitFor(() => expect(onClick).toHaveBeenCalledTimes(1));
  // The frame goes to FFmpeg by number; the whole clip length keeps the index exact.
  expect(invoke).toHaveBeenCalledWith('native_analysis_frame', { path: '/s/send.mp4', index: 60, count: 240 });
  expect(invoke).toHaveBeenCalledWith('native_media_copy_in', { path: '/cache/frames/f.png', from: '/s/send.mp4' });
  // The factory is asked again with the copied Input frame. The row re-asks for the placeholder on
  // the follow-up render, so the copied call is found rather than assumed to be the last one.
  const sent = frameActions.mock.calls.find(([item]) => item?.path === '/in/frame.png')?.[0];
  expect(sent).toBeTruthy();
  expect(sent?.media).toBe('image');
  // The note's wording is localised; only its presence as a status is the contract.
  expect(await screen.findByRole('status')).toBeTruthy();
});

test('a send whose action the copied frame no longer offers fails with an alert and runs nothing', async () => {
  const onClick = vi.fn();
  // Generate's actions changed between the row rendering and the copy: the slot no longer offers "Use first frame".
  const frameActions = vi.fn((item: MediaItem): MediaAction[] => item.path === '/in/frame.png'
    ? [{ label: 'Remove first frame', onClick }]
    : [{ label: 'Use first frame', onClick }]);
  const ui = render(<I18nProvider><StepVideo path="/s/send-error.mp4" src="asset://send-error.mp4" label="Error clip" frameActions={frameActions}/></I18nProvider>);
  const forward = screen.getByRole('button', { name: 'One frame forward (. or Shift+→)' }) as HTMLButtonElement;
  await waitFor(() => expect(forward.disabled).toBe(false));
  const video = ui.container.querySelector('video')!;
  Object.defineProperty(video, 'duration', { value: 10, configurable: true });
  fireEvent.loadedMetadata(video);
  video.currentTime = 2.5;
  fireEvent.timeUpdate(video);
  expect(await screen.findByRole('group', { name: 'Use frame 61:' })).toBeTruthy();
  fireEvent.click(screen.getByRole('button', { name: 'Use first frame' }));
  expect(await screen.findByRole('alert')).toBeTruthy();
  expect(onClick).not.toHaveBeenCalled();
});

test('without frame actions the player has no send row', async () => {
  const ui = render(<I18nProvider><StepVideo path="/s/no-actions.mp4" src="asset://no-actions.mp4" label="Plain clip"/></I18nProvider>);
  const forward = screen.getByRole('button', { name: 'One frame forward (. or Shift+→)' }) as HTMLButtonElement;
  await waitFor(() => expect(forward.disabled).toBe(false));
  expect(ui.container.querySelector('video')).toBeTruthy();
  expect(ui.container.querySelector('[data-frame-send]')).toBeNull();
});

test('the web path reports the decoded video size through onSize', () => {
  const onSize = vi.fn();
  const ui = render(<I18nProvider><StepVideo path="/s/size.mp4" src="asset://size.mp4" label="Size" onSize={onSize}/></I18nProvider>);
  const video = ui.container.querySelector('video')!;
  Object.defineProperty(video, 'videoWidth', { value: 640, configurable: true });
  Object.defineProperty(video, 'videoHeight', { value: 360, configurable: true });
  fireEvent.loadedMetadata(video);
  expect(onSize).toHaveBeenCalledWith(640, 360);
});
