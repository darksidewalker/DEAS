import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { I18nProvider } from '../../i18n/I18nProvider';
import { MovieMaker } from './MovieMaker';
import { addScene, editItem, newMovie, setBrief } from '../../lib/movieManifest';

vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (command: string) => command === 'native_movie_list' ? { movies: [], damaged: 0 } : null), isTauri: () => true, convertFileSrc: (p: string) => `asset://${p}`, Channel: class {} }));
// What a stage is bound to cannot be computed: the movie changed between the hand-over being built and being recorded.
vi.mock('../../lib/movieRun', async original => ({ ...await original<typeof import('../../lib/movieRun')>(), captureSceneSubmission: () => null }));

beforeEach(() => { localStorage.clear(); localStorage.setItem('deas.locale.v1', 'en'); });
afterEach(cleanup);

it('a stage that cannot be bound to the movie is refused out loud: nothing is sent, the reason is shown and logged', async () => {
  let m = addScene(addScene(setBrief(newMovie('movie-stale', 'Chase'), { story: 'Anna runs.' }), 5), 5);
  m = editItem(editItem(m, 'seg-1', 'Anna runs.'), 'seg-2', 'Ben hides.');
  localStorage.setItem('deas.pref.wizards.movie.draft', JSON.stringify({ movie: m, dirty: true }));
  const onPrepare = vi.fn();
  const h3 = { category: 'diffusion_models', name: 'h3.safetensors', path: '/m/h3.safetensors', size: 1, info: null, family: 'minimax-h3' };
  render(<I18nProvider><MovieMaker root="/env" models={[h3] as never} onPrepare={onPrepare}/></I18nProvider>);
  await waitFor(() => expect(document.querySelector('[data-movie-scene-card="seg-1"]')).toBeTruthy());
  fireEvent.click(document.querySelector('[data-movie-scene-card="seg-1"]')!);
  const refused = () => vi.mocked(invoke).mock.calls.filter(c => c[0] === 'native_logs_movie_notice' && (c[1] as { operation: string }).operation === 'submission-stale').length;
  fireEvent.click(document.querySelector('[data-movie-segment="seg-1"] [data-movie-shot-make]')!);
  expect(onPrepare).not.toHaveBeenCalled();
  expect(document.querySelector('.error-message')?.textContent).toBeTruthy();
  expect(refused()).toBe(1);
  // *Make the movie* stops there instead of trying for ever.
  fireEvent.click(document.querySelector('[data-movie-run]')!);
  await waitFor(() => expect(refused()).toBe(2));
  expect(onPrepare).not.toHaveBeenCalled();
  expect((document.querySelector('[data-movie-run]') as HTMLButtonElement).disabled).toBe(false);
  expect(screen.queryByText(/Working:/)).toBeNull();
});
