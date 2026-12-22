import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { I18nProvider } from '../../i18n/I18nProvider';
import type { SceneInputs as Inputs } from '../../lib/movieManifest';
import { SceneInputs } from './SceneInputs';

vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
const picks = ['a.png', 'b.png', 'clip.mp4'].map(name => ({ name, path: `/in/${name}`, src: name, media: name.endsWith('mp4') ? 'video' as const : 'image' as const }));
vi.mock('../media/MediaPanel', () => ({ MediaPanel: ({ onSelect }: { onSelect: (x: unknown) => void }) => <>{picks.map(p => <button key={p.name} type="button" onClick={() => onSelect(p)}>{`pick ${p.name}`}</button>)}</> }));
beforeEach(() => {
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function (this: HTMLDialogElement) { this.open = true; } });
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function (this: HTMLDialogElement) { this.open = false; } });
  localStorage.setItem('deas.locale.v1', 'en'); });
afterEach(cleanup);

it('an LTX scene takes frames, timed keyframes and a source clip with its strength, all at once', () => {
  let now: Inputs = {};
  const Host = () => { const [inputs, set] = useState<Inputs>({}); now = inputs; return <SceneInputs family="ltx-2" title="Scene" inputs={inputs} seconds={5} toSrc={p => p} onChange={set} onInsert={() => undefined} onClose={() => undefined}/>; };
  render(<I18nProvider><Host/></I18nProvider>);
  const assign = (file: string, role: string) => {
    fireEvent.click(screen.getByText(`pick ${file}`));
    fireEvent.change(document.querySelector('[data-video-roles] select')!, { target: { value: role } });
    fireEvent.click(document.querySelector(`[data-video-role="${role}"]`)!);
  };
  assign('a.png', 'first'); assign('b.png', 'reference'); assign('clip.mp4', 'source');
  expect(now).toMatchObject({ first: { path: '/in/a.png' }, source: { path: '/in/clip.mp4' }, refs: [{ path: '/in/b.png', second: 5, strength: 1 }] }); // not on top of the first frame
  expect([...document.querySelectorAll('[data-video-role-card]')].map(e => e.getAttribute('data-video-role-card'))).toEqual(['first', 'source']);
  const strength = () => document.querySelector('[data-scene-source-strength] input') as HTMLInputElement;
  expect(strength().value).toBe('1');
  fireEvent.change(strength(), { target: { value: '0.35' } });
  expect(now.sourceStrength).toBe(0.35);
  assign('a.png', 'last');
  expect([now.sourceStrength, now.last?.path, now.refs?.length]).toEqual([0.35, '/in/a.png', 1]); // editing one part keeps the others
  fireEvent.click(document.querySelector('[data-video-role-remove="source"]')!);
  expect([now.source, now.sourceStrength]).toEqual([undefined, undefined]);
});
