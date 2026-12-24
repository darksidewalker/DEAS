import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { bundledCatalog, I18nProvider, LOCALE_STORAGE_KEY } from '../../i18n/I18nProvider';
import { matchEntries, searchIndex } from '../../lib/search';
import { isRegionRows, type RegionGate, type RegionRow } from '../../lib/regions';
import { RegionEditorDialog } from './RegionEditorDialog';

let last: RegionRow[] = [];
const closed = vi.fn();
const row = (over: Partial<RegionRow> = {}): RegionRow => ({ on: true, prompt: 'fox', weight: 2, x: 0, y: 0, width: 0.5, height: 1, ...over });
function Host({ rows = [], gate = '', untested }: { rows?: RegionRow[]; gate?: RegionGate; untested?: boolean }) {
  const [value, setValue] = useState(rows);
  return <I18nProvider><RegionEditorDialog value={value} onChange={v => { last = v; setValue(v); }} size={{ width: 1000, height: 500 }} gate={gate} untested={untested} onClose={closed}/></I18nProvider>;
}
// jsdom's PointerEvent drops the coordinates.
beforeEach(() => {
  vi.stubGlobal('PointerEvent', class extends MouseEvent { pointerId: number; constructor(type: string, init: PointerEventInit = {}) { super(type, init); this.pointerId = init.pointerId ?? 1; } });
  localStorage.setItem(LOCALE_STORAGE_KEY, 'en'); last = []; closed.mockClear();
  Object.assign(HTMLDialogElement.prototype, { showModal(this: HTMLDialogElement) { this.open = true; }, close(this: HTMLDialogElement) { this.open = false; } });
});
afterEach(() => { cleanup(); localStorage.clear(); vi.unstubAllGlobals(); });
const canvas = () => { const el = document.querySelector<HTMLElement>('[data-region-canvas]')!; el.getBoundingClientRect = () => ({ left: 100, top: 50, width: 1000, height: 500, right: 1100, bottom: 550, x: 100, y: 50, toJSON: () => ({}) }); return el; };
const at = (x: number, y: number) => ({ pointerId: 1, button: 0, clientX: 100 + x * 1000, clientY: 50 + y * 500 });
const box = (i: number) => document.querySelector<HTMLElement>(`[data-region-box="${i}"]`)!;
const item = (i: number) => within(document.querySelector<HTMLElement>(`[data-region-row="${i}"]`)!);

test('a drag on the canvas draws a box, a click does not, and a box drags and resizes inside the canvas', () => {
  render(<Host/>);
  const c = canvas();
  expect(screen.getByRole('heading').textContent).toContain('1000 × 500');
  fireEvent.pointerDown(c, at(0.2, 0.2)); fireEvent.pointerMove(c, at(0.201, 0.2)); fireEvent.pointerUp(c, at(0.201, 0.2));
  expect(last).toEqual([]);
  fireEvent.pointerDown(c, at(0.8, 0.9)); fireEvent.pointerMove(c, at(0.301, 0.4)); fireEvent.pointerUp(c, at(0.301, 0.4));
  expect(last).toEqual([{ on: true, prompt: '', weight: 2, x: 0.3, y: 0.4, width: 0.5, height: 0.5 }]);
  fireEvent.pointerDown(box(0), at(0.5, 0.5)); fireEvent.pointerMove(c, at(0.9, 0.4)); fireEvent.pointerUp(c, at(0.9, 0.4));
  expect(last[0]).toMatchObject({ x: 0.5, y: 0.3, width: 0.5, height: 0.5 });
  fireEvent.pointerDown(box(0).querySelector('[data-region-corner]')!, at(1, 0.8)); fireEvent.pointerMove(c, at(0.7, 2)); fireEvent.pointerUp(c, at(0.7, 2));
  expect(last[0]).toMatchObject({ x: 0.5, y: 0.3, width: 0.2, height: 0.7 });
  // A cancelled drag puts the box back.
  const before = last[0];
  fireEvent.pointerDown(box(0), at(0.6, 0.5)); fireEvent.pointerMove(c, at(0.2, 0.5)); fireEvent.pointerCancel(c, at(0.2, 0.5));
  expect(last[0]).toEqual(before);
  expect(isRegionRows(last)).toBe(true);
});
test('a focused box takes the keyboard: arrows move, Shift resizes, Delete removes', () => {
  render(<Host rows={[row(), row({ prompt: '', x: 0.5 })]}/>);
  expect(box(0).getAttribute('aria-label')).toBe('Region 1: fox. Left 0 %, top 0 %, width 50 %, height 100 %');
  expect(box(1).getAttribute('aria-label')).toContain('no prompt yet');
  fireEvent.keyDown(box(0), { key: 'ArrowRight' });
  expect(last[0]).toMatchObject({ x: 0.01, width: 0.5 });
  fireEvent.keyDown(box(0), { key: 'ArrowUp', shiftKey: true });
  expect(last[0]).toMatchObject({ y: 0, height: 0.99 });
  fireEvent.keyDown(box(0), { key: 'Delete' });
  expect(last).toEqual([row({ prompt: '', x: 0.5 })]);
});
test('the list edits prompt, strength, place and the switch, and stops at eight regions', () => {
  render(<Host rows={[row()]} untested/>);
  expect(document.querySelector('[data-region-untested]')).not.toBeNull();
  fireEvent.change(item(0).getByRole('textbox', { name: 'Prompt of region 1' }), { target: { value: '' } });
  expect(document.querySelector('[data-region-no-prompt]')).not.toBeNull();
  fireEvent.change(item(0).getByRole('textbox', { name: 'Prompt of region 1' }), { target: { value: 'an owl' } });
  fireEvent.change(item(0).getByRole('slider', { name: 'Strength of region 1' }), { target: { value: '1.5' } });
  fireEvent.change(item(0).getByRole('spinbutton', { name: 'Exact strength of region 1' }), { target: { value: '7' } });
  fireEvent.change(item(0).getByRole('spinbutton', { name: 'Region 1: Width (%)' }), { target: { value: '30' } });
  // Wider than the canvas is not taken.
  fireEvent.change(item(0).getByRole('spinbutton', { name: 'Region 1: Left (%)' }), { target: { value: '90' } });
  expect(last).toEqual([row({ prompt: 'an owl', weight: 7, width: 0.3 })]);
  fireEvent.click(item(0).getByRole('checkbox', { name: 'Region 1' }));
  expect(last[0].on).toBe(false);
  expect(document.querySelector('[data-region-count]')!.textContent).toBe('0 of 1 on');
  const add = screen.getByRole('button', { name: 'Add region' }) as HTMLButtonElement;
  for (let i = 0; i < 7; i++) fireEvent.click(add);
  expect(last).toHaveLength(8);
  expect(add.disabled).toBe(true);
  const c = canvas();
  fireEvent.pointerDown(c, at(0.1, 0.1)); fireEvent.pointerMove(c, at(0.9, 0.9)); fireEvent.pointerUp(c, at(0.9, 0.9));
  expect(last).toHaveLength(8);
  fireEvent.click(item(3).getByRole('button', { name: 'Remove region 4' }));
  expect(last).toHaveLength(7);
  fireEvent.click(screen.getByRole('button', { name: 'Remove all' }));
  expect(last).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Close' }));
  expect(closed).toHaveBeenCalledTimes(1);
});
test('a closed gate says why and leaves the rows editable; search finds the editor', () => {
  render(<Host rows={[row()]} gate="mode" untested/>);
  expect(document.querySelector('[data-region-gate="mode"]')!.textContent).toBe(bundledCatalog.dictionaries.en['studio.regions.reason.mode']);
  expect(document.querySelector('[data-region-untested]')).toBeNull();
  fireEvent.click(item(0).getByRole('button', { name: 'Remove region 1' }));
  expect(last).toEqual([]);
  const entry = searchIndex.find(e => e.target === '[data-open-regions]')!;
  expect(matchEntries(searchIndex, 'regional prompting', k => bundledCatalog.dictionaries.en[k])).toContain(entry);
});
