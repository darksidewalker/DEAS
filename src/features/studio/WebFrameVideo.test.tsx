import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { WebFrameVideo } from './WebFrameVideo';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => true) }));
beforeEach(() => {
  localStorage.setItem('deas.locale.v1', 'en');
  vi.mocked(invoke).mockImplementation(async cmd => cmd === 'native_tve_finish_inspect' ? [{ fpsNumerator: 24000, fpsDenominator: 1001 }] : undefined);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.clearAllMocks(); });

test('web player reads the frame rate once and steps whole frames', async () => {
  const ui = render(<I18nProvider><WebFrameVideo path="/w/clip.mp4" src="asset://clip.mp4" label="Clip"/></I18nProvider>);
  const forward = screen.getByRole('button', { name: 'One frame forward (. or Shift+→)' }) as HTMLButtonElement;
  await waitFor(() => expect(forward.disabled).toBe(false));
  expect(invoke).toHaveBeenCalledWith('native_tve_finish_inspect', { paths: ['/w/clip.mp4'] });
  const video = ui.container.querySelector('video')!;
  Object.defineProperty(video, 'duration', { value: 10, configurable: true });
  const pause = vi.spyOn(video, 'pause').mockImplementation(() => {});
  video.currentTime = 0;
  fireEvent.click(forward);
  const fps = 24000 / 1001;
  expect(pause).toHaveBeenCalled();
  expect(video.currentTime).toBeCloseTo(1.5 / fps, 6);
  expect(screen.getByText('Frame 2')).toBeTruthy();
  fireEvent.click(screen.getByRole('button', { name: 'One frame back (, or Shift+←)' }));
  expect(video.currentTime).toBeCloseTo(0.5 / fps, 6);
  // A second player for the same file reuses the cached rate: no second probe.
  ui.unmount();
  render(<I18nProvider><WebFrameVideo path="/w/clip.mp4" src="asset://clip.mp4" label="Clip"/></I18nProvider>);
  await waitFor(() => expect((screen.getByRole('button', { name: 'One frame forward (. or Shift+→)' }) as HTMLButtonElement).disabled).toBe(false));
  expect(vi.mocked(invoke).mock.calls.filter(([c]) => c === 'native_tve_finish_inspect')).toHaveLength(1);
});

test('an unknown frame rate leaves the buttons disabled', async () => {
  vi.mocked(invoke).mockRejectedValue(new Error('TVE_FINISH_PLAN'));
  render(<I18nProvider><WebFrameVideo path="/w/broken.mp4" src="asset://broken.mp4" label="Broken"/></I18nProvider>);
  await waitFor(() => expect(invoke).toHaveBeenCalled());
  expect((screen.getByRole('button', { name: 'One frame forward (. or Shift+→)' }) as HTMLButtonElement).disabled).toBe(true);
  expect(document.querySelector('[data-frame-counter]')).toBeNull();
});
