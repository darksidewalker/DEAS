import { cleanup, render, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { TrimWaveform } from './TrimWaveform';

const invoke = vi.fn();
let tauri = true;
vi.mock('@tauri-apps/api/core', () => ({
  isTauri: () => tauri,
  invoke: (...args: unknown[]) => invoke(...args),
}));
afterEach(cleanup);
vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);

it('renders one bar per native peak with the crop window over it', async () => {
  invoke.mockResolvedValue([0.2, 0.8, 1, 0.4]);
  const { container } = render(
    <TrimWaveform path="/tmp/clip.mp4" name="clip.mp4" duration={10} start={2} end={6} />,
  );
  const waveform = await waitFor(() => {
    const w = container.querySelector('[data-waveform="clip.mp4"]') as HTMLElement | null;
    expect(w).not.toBeNull();
    return w as HTMLElement;
  });
  expect(invoke).toHaveBeenCalledWith('native_media_audio_peaks', { path: '/tmp/clip.mp4', buckets: 128 });
  const bars = waveform.querySelectorAll('.reference-media-waveform-bars > span');
  expect(bars.length).toBe(4);
  expect((bars[1] as HTMLElement).style.height).toBe('80%');
  const window = waveform.querySelector('.reference-media-strip-window') as HTMLElement;
  expect(window.style.left).toBe('20%');
  expect(window.style.width).toBe('40%');
});

it('stays hidden without audio, without a host, or without a duration', async () => {
  invoke.mockResolvedValue([]);
  const { container, unmount } = render(
    <TrimWaveform path="/tmp/clip.mp4" name="clip.mp4" duration={10} start={2} end={6} />,
  );
  await waitFor(() => expect(invoke).toHaveBeenCalled());
  unmount();
  expect(container.querySelector('[data-waveform]')).toBeNull();
  tauri = false;
  const { container: c2 } = render(
    <TrimWaveform path="/tmp/clip.mp4" name="clip.mp4" duration={10} start={2} end={6} />,
  );
  expect(c2.querySelector('[data-waveform]')).toBeNull();
  tauri = true;
  const { container: c3 } = render(
    <TrimWaveform path="/tmp/clip.mp4" name="clip.mp4" duration={null} start={2} end={6} />,
  );
  expect(c3.querySelector('[data-waveform]')).toBeNull();
});

it('hides itself when the native probe fails', async () => {
  invoke.mockRejectedValue(new Error('ffmpeg missing'));
  const { container } = render(
    <TrimWaveform path="/tmp/clip.mp4" name="clip.mp4" duration={10} start={0} end={10} />,
  );
  await waitFor(() => expect(invoke).toHaveBeenCalled());
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(container.querySelector('[data-waveform]')).toBeNull();
});
