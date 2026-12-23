import { afterEach, expect, test, vi } from 'vitest';
import { cleanup, fireEvent, render } from '@testing-library/react';
import { mediaSourceKind, useMediaFault } from './useMediaFault';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined), isTauri: () => true }));
const { invoke } = await import('@tauri-apps/api/core');
afterEach(() => { cleanup(); vi.clearAllMocks(); });

function Preview({ job }: { job: string }) {
  const fault = useMediaFault(job);
  return <div onLoadedDataCapture={fault.onLoadedDataCapture}>
    <video data-testid="a" src="blob:a" onError={fault.onError}/><video data-testid="b" src="blob:b" onError={fault.onError}/>
    <p data-testid="text">{fault.text}</p>
  </div>;
}
const fail = (el: HTMLElement) => { Object.defineProperty(el, 'error', { configurable: true, value: { code: 4, message: '' } }); fireEvent.error(el); };

test('the text goes when the player that failed loads, not when another one does', () => {
  const v = render(<Preview job="1"/>), text = () => v.getByTestId('text').textContent;
  fail(v.getByTestId('a'));
  expect(text()).toBe('error 4');
  expect(invoke).toHaveBeenCalledWith('native_logs_media_playback_error', { code: 4, source: 'blob' });
  fireEvent.loadedData(v.getByTestId('b'));
  expect(text()).toBe('error 4');
  fireEvent.loadedData(v.getByTestId('a'));
  expect(text()).toBe('');
});

test('the text goes when another result is shown', () => {
  const v = render(<Preview job="1"/>);
  fail(v.getByTestId('a'));
  v.rerender(<Preview job="2"/>);
  expect(v.getByTestId('text').textContent).toBe('');
});

test('the source kind never carries an address', () => {
  expect(['', 'blob:x', 'http://asset.localhost/C%3A/v.mp4', 'asset://localhost/v.mp4', 'http://127.0.0.1:8188/view?filename=v.mp4'].map(mediaSourceKind)).toEqual(['empty', 'blob', 'asset', 'asset', 'backend']);
});
