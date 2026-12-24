import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { I18nProvider } from '../../i18n/I18nProvider';
import { collectMatches } from '../../lib/findText';
import { searchIndex, revealTarget } from '../../lib/search';
import { FindBar } from './FindBar';

let page: HTMLElement;
beforeEach(() => {
  localStorage.setItem('deas.locale.v1', 'en');
  page = document.createElement('main');
  document.body.append(page);
});
afterEach(() => { cleanup(); page.remove(); localStorage.clear(); vi.unstubAllGlobals(); delete (Range.prototype as Partial<Range>).getClientRects; });

const mount = (html: string) => { page.innerHTML = html; return render(<I18nProvider><FindBar /></I18nProvider>); };
const ctrlF = (target: Element | Window = window) => fireEvent.keyDown(target, { key: 'f', ctrlKey: true });
const query = () => screen.getByRole('textbox', { name: 'Find in this view' }) as HTMLInputElement;
const type = (value: string) => fireEvent.change(query(), { target: { value } });
const count = () => screen.getByRole('status').textContent;

test('Ctrl+F opens the bar, counts matches and leaves hidden views, closed details and lists out', () => {
  mount(`<section><p>Blue <b>sky</b> over a blue sea</p></section>
    <section hidden><p>blue hidden tab</p></section>
    <div style="display:none">blue collapsed</div>
    <div style="visibility:hidden">blue invisible</div>
    <details><summary>Closed blue summary</summary><p>blue inside</p></details>
    <select><option>blue option</option></select>
    <div class="aio-topbar"><div class="aio-tabs">blue tab band</div></div>`);
  expect(screen.queryByRole('dialog')).toBeNull();
  ctrlF();
  expect(document.activeElement).toBe(query());
  expect(count()).toBe('');
  type('BLUE');
  expect(count()).toBe('1 of 3');
  type('nothing here');
  expect(count()).toBe('No matches');
  expect((screen.getByRole('button', { name: 'Next match' }) as HTMLButtonElement).disabled).toBe(true);
});

test('a match may cross inline elements and adjacent text nodes, not separate blocks', () => {
  page.innerHTML = '<p>Sun<em>set</em> light</p><p>sun</p><p>set</p>';
  page.querySelector('p')!.append(' and sun', 'set');
  const found = collectMatches(page, 'sunset').matches;
  expect(found.map(match => 'range' in match && match.range.toString())).toEqual(['Sunset', 'sunset']);
  // The text is read, never wrapped.
  expect(page.innerHTML).toBe('<p>Sun<em>set</em> light and sunset</p><p>sun</p><p>set</p>');
});

test('Enter, Shift+Enter and the arrows walk the matches and wrap', () => {
  mount('<p>fox</p><p>fox</p><p>fox</p>');
  ctrlF(); type('fox');
  expect(count()).toBe('1 of 3');
  fireEvent.keyDown(query(), { key: 'Enter' });
  fireEvent.keyDown(query(), { key: 'Enter' });
  expect(count()).toBe('3 of 3');
  fireEvent.keyDown(query(), { key: 'Enter' });
  expect(count()).toBe('1 of 3');
  fireEvent.keyDown(query(), { key: 'Enter', shiftKey: true });
  expect(count()).toBe('3 of 3');
  fireEvent.click(screen.getByRole('button', { name: 'Next match' }));
  expect(count()).toBe('1 of 3');
  fireEvent.click(screen.getByRole('button', { name: 'Previous match' }));
  expect(count()).toBe('3 of 3');
  fireEvent.keyDown(window, { key: 'F3' });
  expect(count()).toBe('1 of 3');
});

test('Enter in the bar never reaches window shortcuts such as Ctrl+Enter for Run', () => {
  mount('<p>fox</p>');
  ctrlF(); type('fox');
  const run = vi.fn();
  window.addEventListener('keydown', run);
  fireEvent.keyDown(query(), { key: 'Enter', ctrlKey: true });
  fireEvent.keyDown(query(), { key: 'Escape' });
  window.removeEventListener('keydown', run);
  expect(run).not.toHaveBeenCalled();
});

test('a prompt field is searched without changing its value or selection; Escape returns to it and the query is kept', () => {
  mount('<textarea aria-label="prompt">a red fox and a red hat</textarea><input type="password" value="red">');
  const prompt = screen.getByRole('textbox', { name: 'prompt' }) as HTMLTextAreaElement;
  prompt.focus(); prompt.setSelectionRange(2, 5);
  ctrlF(prompt); type('red');
  expect(count()).toBe('1 of 2');
  fireEvent.keyDown(query(), { key: 'Enter' });
  expect([prompt.value, prompt.selectionStart, prompt.selectionEnd]).toEqual(['a red fox and a red hat', 2, 5]);
  fireEvent.keyDown(query(), { key: 'Escape' });
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(document.activeElement).toBe(prompt);
  ctrlF(prompt);
  expect(query().value).toBe('red');
  expect(count()).toBe('1 of 2');
  expect(query().selectionEnd! - query().selectionStart!).toBe(3);
});

test('the view changing under the open bar updates the count and keeps the current match', async () => {
  mount('<section id="a"><p>owl</p><p>owl</p></section><section id="b" hidden><p>owl</p><p>owl</p><p>owl</p></section>');
  ctrlF(); type('owl');
  fireEvent.keyDown(query(), { key: 'Enter' });
  expect(count()).toBe('2 of 2');
  act(() => { page.querySelector('#a')!.append(Object.assign(document.createElement('p'), { textContent: 'owl' })); });
  await waitFor(() => expect(count()).toBe('2 of 3'));
  act(() => { page.querySelector('#a')!.setAttribute('hidden', ''); page.querySelector('#b')!.removeAttribute('hidden'); });
  await waitFor(() => expect(count()).toBe('2 of 3'));
});

test('an open modal dialog is the view and takes the bar inside; an embedded page is reported', async () => {
  mount('<p>cat behind</p><iframe title="Comfy"></iframe>');
  ctrlF(); type('cat');
  expect(count()).toBe('1 of 1');
  expect(screen.getByText('Embedded pages such as the Comfy editor are not searched.')).toBeTruthy();
  const dialog = document.createElement('dialog');
  dialog.setAttribute('open', '');
  dialog.innerHTML = '<p>cat one</p><p>cat two</p>';
  act(() => { page.append(dialog); });
  await waitFor(() => expect(count()).toBe('1 of 2'));
  expect(dialog.contains(query())).toBe(true);
  expect(screen.queryByText('Embedded pages such as the Comfy editor are not searched.')).toBeNull();
});

test('matches are registered as CSS highlights, the current one on top, and removed on close', () => {
  const registry = new Map<string, { ranges: Range[]; priority: number }>();
  vi.stubGlobal('CSS', { highlights: registry });
  vi.stubGlobal('Highlight', class { ranges: Range[]; priority = 0; constructor(...ranges: Range[]) { this.ranges = ranges; } });
  mount('<p>ant</p><p>ant</p>');
  ctrlF(); type('ant');
  fireEvent.keyDown(query(), { key: 'Enter' });
  expect(registry.get('deas-find')!.ranges).toHaveLength(2);
  expect(registry.get('deas-find-current')!.ranges[0].startContainer.parentElement).toBe(page.querySelectorAll('p')[1]);
  expect(document.querySelectorAll('.find-box')).toHaveLength(0);
  fireEvent.keyDown(query(), { key: 'Escape' });
  expect(registry.size).toBe(0);
});

test('without the highlight API, and always inside fields, matches are boxes in a separate layer', () => {
  Range.prototype.getClientRects = () => [{ left: 10, top: 20, width: 30, height: 12 }] as unknown as DOMRectList;
  mount('<p>bee</p><textarea>bee</textarea>');
  const before = page.innerHTML;
  ctrlF(); type('bee');
  const boxes = document.querySelectorAll('.find-layer .find-box');
  expect(boxes).toHaveLength(2);
  expect(boxes[0].classList.contains('is-current')).toBe(true);
  expect(boxes[1].classList.contains('is-current')).toBe(false);
  expect(page.innerHTML).toBe(before);
  fireEvent.keyDown(query(), { key: 'Escape' });
  expect(document.querySelectorAll('.find-box')).toHaveLength(0);
});

test('global search opens the bar in place', () => {
  mount('<p>x</p>');
  const entry = searchIndex.find(item => item.label === 'find.title')!;
  expect(entry.inPlace).toBe(true);
  act(() => { expect(revealTarget(entry.target).state).toBe('revealed'); });
  expect(document.activeElement).toBe(query());
});
