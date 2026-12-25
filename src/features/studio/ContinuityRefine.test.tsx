import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { I18nProvider } from '../../i18n/I18nProvider';
import { ContinuityRefine, type ClipRefineSetup } from './ContinuityRefine';
import { readH3Session } from '../../lib/jobs';
import { isRefinable } from '../../lib/clipRefine';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('../../lib/jobs', () => ({ readH3Session: vi.fn() }));

const clip = (clipId: string, extra = {}) => ({ clipId, parent: null, frames: 124, completed: 1, export: null, width: 1152, height: 672, prompt: `prompt of ${clipId}`, ...extra });
const setup = (extra: Partial<ClipRefineSetup> = {}): ClipRefineSetup => ({ finish: 'Hi-Res 2K', size: (w, h) => ({ width: w * 2, height: h * 2 }), problem: () => '', run: vi.fn(async () => true), ...extra });
const ui = (s: ClipRefineSetup, session = 'film', running = false) => <I18nProvider><ContinuityRefine endpoint="http://b" session={session} running={running} setup={s}/></I18nProvider>;
const openIt = () => { const b = document.querySelector('[data-cont-refine-open]')!; if (b.getAttribute('aria-expanded') === 'false') fireEvent.click(b); };
const pick = async (id: string) => { openIt(); await waitFor(() => expect(document.querySelector(`[data-cont-refine-clip] option[value="${id}"]`)).toBeTruthy()); fireEvent.change(document.querySelector('[data-cont-refine-clip]')!, { target: { value: id } }); };
const run = () => document.querySelector('[data-cont-refine-run]') as HTMLButtonElement;
beforeEach(() => { Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function (this: HTMLDialogElement) { this.open = true; } }); localStorage.setItem('deas.locale.v1', 'en'); vi.mocked(readH3Session).mockResolvedValue({ latestId: 'take2', clips: [clip('take2'), clip('take1', { modeFamily: 'ref2va' }), clip('old', { width: undefined, height: undefined })] }); });
afterEach(() => { cleanup(); vi.clearAllMocks(); });

test('only clips with a usable size and length can be refined', () => {
  expect([{}, { frames: 125 }, { width: 1150 }, { height: undefined }, { frames: null }].map(x => isRefinable(clip('a', x) as never))).toEqual([true, false, false, false, false]);
});

test('a saved clip runs again with its own or an edited prompt, as often as wanted', async () => {
  const s = setup();
  render(ui(s));
  await pick('take2');
  expect([...document.querySelectorAll('[data-cont-refine-clip] option')].map(o => (o as HTMLOptionElement).value)).toEqual(['', 'take2', 'take1']);
  const prompt = document.querySelector('[data-cont-refine-prompt]') as HTMLTextAreaElement;
  expect(prompt.value).toBe('prompt of take2');
  expect(document.querySelector('[data-cont-refine-finish]')!.textContent).toBe('Hi-Res 2K: result 2304 × 1344');
  await act(async () => { fireEvent.click(run()); });
  expect(s.run).toHaveBeenLastCalledWith(expect.objectContaining({ clipId: 'take2', width: 1152, height: 672, frames: 124 }), 'prompt of take2', false);
  expect(document.querySelector('[data-cont-refine-started]')).toBeTruthy();
  fireEvent.change(prompt, { target: { value: 'sharper skin' } });
  await act(async () => { fireEvent.click(run()); });
  expect(s.run).toHaveBeenCalledTimes(2);
  expect(vi.mocked(s.run).mock.calls[1][1]).toBe('sharper skin');
  // A clip made with references says that they are not part of the draft.
  await pick('take1');
  expect(screen.getByText(/made with references/)).toBeTruthy();
});

test('a reason blocks it, a refused start and an error are said, and another session forgets the choice', async () => {
  const s = setup({ problem: c => c.clipId === 'take1' ? 'no LoRA' : '', run: vi.fn(async () => false) });
  const view = render(ui(s));
  await pick('take1');
  expect([document.querySelector('[data-cont-refine-problem]')!.textContent, run().disabled]).toEqual(['no LoRA', true]);
  await pick('take2');
  await act(async () => { fireEvent.click(run()); });
  expect(document.querySelector('[data-cont-refine-error]')!.textContent).toContain('could not start');
  vi.mocked(s.run).mockRejectedValueOnce(new Error('backend refused'));
  await act(async () => { fireEvent.click(run()); });
  expect(document.querySelector('[data-cont-refine-error]')!.textContent).toBe('backend refused');
  view.rerender(ui(s, 'other'));
  await waitFor(() => expect(readH3Session).toHaveBeenLastCalledWith('http://b', 'other'));
  expect(run()).toBeNull();
});

test('a finished step brings its new clip into the list', async () => {
  const s = setup(), view = render(ui(s, 'film', true));
  expect(readH3Session).not.toHaveBeenCalled(); // nothing is read before it is opened
  openIt();
  await waitFor(() => expect(readH3Session).toHaveBeenCalledTimes(1));
  vi.mocked(readH3Session).mockResolvedValue({ latestId: 'take3', clips: [clip('take3')] });
  view.rerender(ui(s, 'film', false));
  await pick('take3');
});

test('a clip made with references can take the pictures set in Generate, off until ticked', async () => {
  const s = setup({ references: 2 });
  render(ui(s));
  await pick('take2');
  expect(document.querySelector('[data-cont-refine-references]')).toBeNull();
  await pick('take1');
  const box = screen.getByRole('checkbox', { name: 'Use the 2 reference pictures set in Generate' }) as HTMLInputElement;
  expect(box.checked).toBe(false);
  fireEvent.click(box);
  await act(async () => { fireEvent.click(run()); });
  expect(s.run).toHaveBeenLastCalledWith(expect.objectContaining({ clipId: 'take1' }), 'prompt of take1', true);
  // The tick means nothing for a clip without references.
  await pick('take2');
  await act(async () => { fireEvent.click(run()); });
  expect(s.run).toHaveBeenLastCalledWith(expect.objectContaining({ clipId: 'take2' }), 'prompt of take2', false);
});

test('a kept draft shows its text and size and is deleted only after a question; Continuity clips have no such button', async () => {
  vi.mocked(readH3Session).mockResolvedValue({ latestId: 'take2', clips: [clip('take2', { bytes: 165 * 1024 ** 2 })] });
  const remove = vi.fn(async () => {});
  const view = render(<I18nProvider><ContinuityRefine endpoint="http://b" session="deas-drafts" running={false} setup={setup()} onDelete={remove}/></I18nProvider>);
  await pick('take2');
  expect(document.querySelector('[data-cont-refine-clip] option[value="take2"]')!.textContent).toMatch(/^prompt of take2 · take2 · 5\.17 s · 1152 × 672 · 165 MB/);
  const ask = () => { fireEvent.click(document.querySelector('[data-draft-delete]')!); return document.querySelector('dialog.confirm-dialog')!; };
  expect(ask().textContent).toContain('165 MB');
  fireEvent.click(document.querySelectorAll('dialog.confirm-dialog button')[1]!);
  expect(remove).not.toHaveBeenCalled();
  vi.mocked(readH3Session).mockResolvedValue({ latestId: null, clips: [] });
  ask();
  await act(async () => { fireEvent.click(document.querySelector('dialog.confirm-dialog [data-confirm-dialog]')!); });
  expect(remove).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ clipId: 'take2' }));
  await waitFor(() => expect(document.querySelector('[data-cont-refine-clip]')!.textContent).toContain('No draft yet'));
  view.unmount();
  vi.mocked(readH3Session).mockResolvedValue({ latestId: 'take2', clips: [clip('take2')] });
  render(ui(setup()));
  await pick('take2');
  expect(document.querySelector('[data-draft-delete]')).toBeNull();
});
