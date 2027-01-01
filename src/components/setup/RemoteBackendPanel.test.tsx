import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { RemoteBackendPanel } from './RemoteBackendPanel';
import { I18nProvider } from '../../i18n/I18nProvider';
import type { NativeBackendStatus } from '../../lib/setup';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
afterEach(() => { cleanup(); vi.resetAllMocks(); });

const tunnel = 'http://127.0.0.1:40001';
const mount = (handshake: () => unknown) => {
  const connect = vi.fn(), status = vi.fn<(s: NativeBackendStatus | null) => void>();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'native_environment_info') return { remote: { url: 'http://192.0.2.7:8188', endpoint: tunnel } };
    if (command === 'native_split_handshake') { expect(args).toEqual({ baseUrl: tunnel, token: null }); return handshake(); }
    throw new Error(`unexpected ${command}`);
  });
  const view = render(<I18nProvider><RemoteBackendPanel url="http://192.0.2.7:8188" onConnect={connect} onStatusChange={status}/></I18nProvider>);
  return { connect, status, view };
};

test('Studio is connected to the tunnel, never to the machine itself, and the panel names what is there', async () => {
  const { connect, status, view } = mount(() => ({ comfy: '0.50.0', nodes: 1530, missing: [] }));
  await waitFor(() => expect(connect).toHaveBeenCalledWith(tunnel));
  expect(await screen.findByText('Connected: ComfyUI 0.50.0, 1530 nodes.')).toBeTruthy();
  expect(status).toHaveBeenLastCalledWith(expect.objectContaining({ state: 'running', endpoint: tunnel }));
  view.unmount();
  expect(status).toHaveBeenLastCalledWith(null);
});

test('a machine that is off is named and found again; an incomplete one says what to do', async () => {
  let on = false;
  const { status } = mount(() => { if (!on) throw new Error('connection refused'); return { comfy: '0.50.0', nodes: 3, missing: ['MiniMaxH3Director'] }; });
  expect(await screen.findByText(/does not answer/)).toBeTruthy();
  expect(status).toHaveBeenLastCalledWith(expect.objectContaining({ state: 'failed' }));
  on = true;
  fireEvent.click(screen.getByRole('button', { name: 'Test' }));
  expect((await screen.findByRole('alert')).textContent).toContain('MiniMaxH3Director');
});
