import { cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { TrimStrip } from './TrimStrip';

vi.mock('../../i18n/I18nProvider', () => ({ useI18n: () => ({ t: (key: string) => key }) }));
vi.mock('@tauri-apps/api/core', () => ({
  isTauri: () => false,
  convertFileSrc: (p: string) => p,
  invoke: vi.fn(),
}));
afterEach(cleanup);

const WIDTH = 200;
// jsdom's PointerEvent init drops clientX; React keys pointer handlers off the
// event type, so dispatched MouseEvents carry the coordinates instead.
const pointer = (el: HTMLElement, type: string, x: number) => {
  el.dispatchEvent(new window.MouseEvent(type, { bubbles: true, clientX: x }));
};
const rect = (container: HTMLElement) => {
  const strip = container.querySelector('[data-trim-strip]') as HTMLElement;
  strip.getBoundingClientRect = () => ({ x: 0, y: 0, width: WIDTH, height: 44, top: 0, right: WIDTH, bottom: 44, left: 0, toJSON: () => ({}) }) as DOMRect;
  return strip;
};

it('drags the whole window: one atomic onChange, span preserved, clamped at zero', () => {
  const onChange = vi.fn();
  const { container } = render(<TrimStrip path={undefined} name="clip.mp4" duration={10} start={2} end={6} onChange={onChange} />);
  const strip = rect(container);
  pointer(strip, 'pointerdown', 50);
  pointer(strip, 'pointermove', 0); // -2.5 s, clamped to -2 s (start hits zero)
  expect(onChange).toHaveBeenCalledTimes(1);
  expect(onChange).toHaveBeenCalledWith({ trimStart: 0, trimEnd: 4 });
});

it('arrow keys nudge both ends together (0.5 s, Shift 0.1 s) without changing the span', () => {
  const onChange = vi.fn();
  const { container } = render(<TrimStrip path={undefined} name="clip.mp4" duration={10} start={2} end={6} onChange={onChange} />);
  const strip = rect(container);
  fireEvent.keyDown(strip, { key: 'ArrowRight' });
  expect(onChange).toHaveBeenLastCalledWith({ trimStart: 2.5, trimEnd: 6.5 });
  fireEvent.keyDown(strip, { key: 'ArrowLeft' });
  expect(onChange).toHaveBeenLastCalledWith({ trimStart: 1.5, trimEnd: 5.5 });
  fireEvent.keyDown(strip, { key: 'ArrowRight', shiftKey: true });
  const last = onChange.mock.calls.at(-1)![0];
  expect(last.trimStart).toBeCloseTo(2.1, 5);
  expect(last.trimEnd - last.trimStart).toBeCloseTo(4, 5);
});

it('stays inside the 3600 s safety bound instead of the source duration', () => {
  const onChange = vi.fn();
  const { container } = render(<TrimStrip path={undefined} name="clip.mp4" duration={4000} start={3598} end={3600} onChange={onChange} />);
  const strip = rect(container);
  fireEvent.keyDown(strip, { key: 'ArrowRight' }); // 3600 - end = 0 headroom
  expect(onChange).not.toHaveBeenCalled();
  fireEvent.keyDown(strip, { key: 'ArrowLeft' });
  expect(onChange).toHaveBeenCalledWith({ trimStart: 3597.5, trimEnd: 3599.5 });
});

it('is inert without a known duration or without two finite endpoints', () => {
  const onChange = vi.fn();
  const { container } = render(<TrimStrip path={undefined} name="clip.mp4" duration={null} start={2} end={6} onChange={onChange} />);
  expect(container.querySelector('[data-trim-strip]')).toBeNull();
  const { container: c2 } = render(<TrimStrip path={undefined} name="clip.mp4" duration={10} start={Number.NaN} end={6} onChange={onChange} />);
  const strip = rect(c2);
  expect(strip.getAttribute('tabindex')).toBe('-1');
  fireEvent.keyDown(strip, { key: 'ArrowRight' });
  pointer(strip, 'pointerdown', 10);
  pointer(strip, 'pointermove', 150);
  expect(onChange).not.toHaveBeenCalled();
});

it('Shift+arrow steps the window by exactly one frame (1/fps) when fps is known', () => {
  const onChange = vi.fn();
  const { container } = render(<TrimStrip path="/a.mp4" name="a" duration={10} start={2} end={4} fps={25} onChange={onChange} />);
  const strip = rect(container);
  fireEvent.keyDown(strip, { key: 'ArrowRight', shiftKey: true });
  const step = onChange.mock.calls.at(-1)![0];
  expect(step.trimStart).toBeCloseTo(2.04, 6); // 2 + 1/25
  expect(step.trimEnd).toBeCloseTo(4.04, 6);
});

it('without fps Shift+arrow falls back to 0.1 s; plain arrows stay 0.5 s even with fps', () => {
  const onChange = vi.fn();
  const { container } = render(<TrimStrip path="/a.mp4" name="a" duration={10} start={2} end={4} onChange={onChange} />);
  const strip = rect(container);
  fireEvent.keyDown(strip, { key: 'ArrowRight', shiftKey: true });
  const fine = onChange.mock.calls.at(-1)![0];
  expect(fine.trimStart).toBeCloseTo(2.1, 5);
  expect(fine.trimEnd).toBeCloseTo(4.1, 5);
  cleanup();
  const withFps = vi.fn();
  const { container: c2 } = render(<TrimStrip path="/a.mp4" name="a" duration={10} start={2} end={4} fps={25} onChange={withFps} />);
  fireEvent.keyDown(rect(c2), { key: 'ArrowLeft' });
  expect(withFps).toHaveBeenCalledWith({ trimStart: 1.5, trimEnd: 3.5 });
});
