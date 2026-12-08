import { collection, evidence, heldJob } from './Workbench.testHarness';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { pollWorkbench, readCurrentWorkbench } from '../../lib/jobs';

// #88: a missing output file must be reported in place — the job stays selected and its
// remaining outputs stay playable — instead of clearing the selection or hiding rows.
const job = (roles: ('original' | 'processed' | undefined)[] = ['original', 'processed']) => ({
  ...heldJob('avail-job', 'succeeded'),
  outputRoot: '/out',
  outputs: [
    { filename: 'keep.png', subfolder: '', type: 'output' as const, role: roles[0] },
    { filename: 'gone.png', subfolder: '', type: 'output' as const, role: roles[1] },
  ],
});

async function mount(availability: ('available' | 'missing' | 'unvalidated')[], roles: ('original' | 'processed' | undefined)[] = ['original', 'processed']) {
  vi.mocked(readCurrentWorkbench).mockResolvedValue(collection([job(roles)]));
  vi.mocked(pollWorkbench).mockResolvedValue(collection([job(roles)]));
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === 'native_jobs_history_outputs') return availability;
    if (command === 'native_media_star_status') return { starred: false, unavailable: null };
    return { path: '/out', parent: '/', entries: [], truncated: false };
  });
  render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{ models: '/m', output: '/out', input: '/in' }} /></I18nProvider>);
  await waitFor(() => expect(document.querySelector('[data-job-id="avail-job"] .wb-queue-select')).toBeTruthy());
  fireEvent.click(document.querySelector('[data-job-id="avail-job"] .wb-queue-select')!);
}

const chooserButtons = () => [...document.querySelectorAll('.wb-output-choices button')] as HTMLButtonElement[];
const selectedIds = () => [...document.querySelectorAll('.wb-queue-select[aria-current="true"]')]
  .map(el => el.closest('[data-job-id]')!.getAttribute('data-job-id'));

test('a natively-missing output is marked unavailable and the job stays selected', async () => {
  await mount(['available', 'missing']);
  await waitFor(() => expect(chooserButtons()).toHaveLength(2));
  expect(chooserButtons()[0].disabled).toBe(false);
  expect(chooserButtons()[1].disabled).toBe(true);
  expect(chooserButtons()[1].getAttribute('data-output-missing')).toBeTruthy();
  expect(screen.getAllByText(/no longer in the output folder/i).length).toBeGreaterThan(0);
  expect(selectedIds()).toEqual(['avail-job']);
});

test('an unpaired job replaces the missing output with a note and keeps the rest playable', async () => {
  await mount(['available', 'missing'], [undefined, undefined]);
  await waitFor(() => expect(document.querySelectorAll('[data-output-unavailable]').length).toBeGreaterThan(0));
  expect(screen.getByRole('img', { name: 'keep.png' })).toBeTruthy();
  expect([...new Set(selectedIds())]).toEqual(['avail-job']);
});

test('deleting one output keeps the job open and marks only that row', async () => {
  await mount(['available', 'available']);
  await waitFor(() => expect(chooserButtons()).toHaveLength(2));
  act(() => {
    window.dispatchEvent(new CustomEvent('deas-media-deleted', { detail: { deleted: ['/out/gone.png'] } }));
  });
  await waitFor(() => expect(chooserButtons()[1].disabled).toBe(true));
  expect(chooserButtons()[0].disabled).toBe(false);
  expect(screen.getAllByText(/no longer in the output folder/i).length).toBeGreaterThan(0);
  expect(selectedIds()).toEqual(['avail-job']);
});
