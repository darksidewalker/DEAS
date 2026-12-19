import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { CompareView } from './CompareView';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => true), convertFileSrc: (p: string) => p }));

beforeEach(() => {
  localStorage.setItem('deas.locale.v1', 'en');
  // Frame rates are cached per path in a module Map, so every test uses its own frame path.
  vi.mocked(invoke).mockImplementation(async command => command === 'native_tve_finish_inspect' ? [{ fpsNumerator: 24, fpsDenominator: 1 }] : undefined);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.clearAllMocks(); });

test('the video pair steps in lockstep, by button and by the "." key', async () => {
  const ui = render(<I18nProvider><CompareView original="/c/lockstep-original.mp4" originalAlt="Original" edited="/c/lockstep-edited.mp4" editedAlt="Edited" dividerLabel="Split" video framePath="/c/lockstep-edited.mp4"/></I18nProvider>);
  const forward = screen.getByRole('button', { name: 'One frame forward (. or Shift+→)' }) as HTMLButtonElement;
  await waitFor(() => expect(forward.disabled).toBe(false));
  // The edited file's rate sets the step; both step buttons live in their own row.
  expect(invoke).toHaveBeenCalledWith('native_tve_finish_inspect', { paths: ['/c/lockstep-edited.mp4'] });
  expect(forward.closest('.wb-compare-steps')).toBeTruthy();
  expect(screen.getByRole('button', { name: 'One frame back (, or Shift+←)' }).closest('.wb-compare-steps')).toBeTruthy();
  // The first <video> in DOM order is the bottom (original); the one inside .wb-compare-top is the top.
  const videos = Array.from(ui.container.querySelectorAll('video'));
  expect(videos).toHaveLength(2);
  const bottom = videos[0] as HTMLVideoElement;
  const top = ui.container.querySelector('.wb-compare-top video') as HTMLVideoElement;
  expect(top).toBe(videos[1]);
  expect(bottom.getAttribute('src')).toBe('/c/lockstep-original.mp4');
  Object.defineProperty(bottom, 'duration', { value: 10, configurable: true });
  const bottomPause = vi.spyOn(bottom, 'pause').mockImplementation(() => {});
  vi.spyOn(top, 'pause').mockImplementation(() => {});
  bottom.currentTime = 1;
  fireEvent.click(forward);
  // 1 s at 24 fps is frame 24 (0-based); the step lands in the middle of frame 25 in both layers.
  expect(bottomPause).toHaveBeenCalled();
  expect(bottom.currentTime).toBeCloseTo(25.5 / 24, 6);
  expect(top.currentTime).toBeCloseTo(25.5 / 24, 6);
  // jsdom has no layout: give every element a client rect so the shared key handler sees the player as shown.
  vi.spyOn(HTMLElement.prototype, 'getClientRects').mockReturnValue([{ width: 1, height: 1 }] as unknown as DOMRectList);
  fireEvent.keyDown(window, { key: '.' });
  expect(bottom.currentTime).toBeCloseTo(26.5 / 24, 6);
  expect(top.currentTime).toBeCloseTo(26.5 / 24, 6);
});

test('compare without a frame path shows no step buttons and never probes', () => {
  render(<I18nProvider><CompareView original="/c/static-original.mp4" originalAlt="Original" edited="/c/static-edited.mp4" editedAlt="Edited" dividerLabel="Split" video/></I18nProvider>);
  expect(document.querySelector('.wb-compare-steps')).toBeNull();
  expect(screen.queryByRole('button', { name: 'One frame forward (. or Shift+→)' })).toBeNull();
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === 'native_tve_finish_inspect')).toHaveLength(0);
});
