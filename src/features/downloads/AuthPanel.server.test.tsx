// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { I18nProvider } from '../../i18n/I18nProvider';
import { AuthPanel } from './DownloadPluginPanel';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', async original => ({ ...await original<object>(), isTauri: () => true, invoke }));
vi.mock('../../lib/host', async original => ({ ...await original<object>(), webHost: true }));
afterEach(cleanup);

test('on a server the key panel names the server, not a credential store it does not have', async () => {
  invoke.mockImplementation((command: string) => command === 'native_auth_status' ? Promise.resolve([]) : Promise.reject('no'));
  render(<I18nProvider><AuthPanel embedded /></I18nProvider>);
  expect(screen.getByText(/data folder, unencrypted/)).toBeTruthy();
  expect((screen.getByLabelText('Keep on the server (optional)') as HTMLInputElement).checked).toBe(true);
  fireEvent.change(screen.getByLabelText('Token'), { target: { value: 'PRIVATE' } });
  fireEvent.click(screen.getByText('Save token'));
  await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('mounted as a secret'));
  expect(document.body.textContent).not.toMatch(/OS credential store/i);
});
