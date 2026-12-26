// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { I18nProvider } from '../../i18n/I18nProvider';
import { addMedia, newMovie, setMusicFile, songMode, type MovieManifest } from '../../lib/movieManifest';
import { MovieSong } from './MovieSong';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke, isTauri: () => true, convertFileSrc: (p: string) => p }));

let model: 'times' | 'all' | null, lyrics: string | null, state: { movie: MovieManifest };
beforeEach(() => {
  localStorage.clear(); model = 'times'; lyrics = null;
  invoke.mockImplementation(async (command: string) => {
    if (command === 'native_movie_words_status') return { times: !!model, hear: model === 'all', whisper: false, state: 'idle', done: 0, total: 0, error: null };
    if (command === 'native_movie_words_setup') { model = 'all'; return { times: true, hear: true, whisper: false, state: 'completed', done: 0, total: 0, error: null }; }
    if (command === 'native_movie_song_lyrics') return lyrics;
    if (command === 'native_movie_song_words') return [[1, 1.4, 'Lights'], [1.4, 1.6, 'on'], [1.6, 2.4, 'water'], [9, 9.4, 'Run'], [9.4, 10, 'away']];
    if (command === 'native_movie_song_map') return { seconds: 24, bpm: 120, beats: Array.from({ length: 48 }, (_, n) => n / 2), bars: Array.from({ length: 12 }, (_, n) => ({ at: n * 2, change: 0.1 })) };
    throw new Error(command);
  });
});
afterEach(() => { cleanup(); vi.clearAllMocks(); });
const q = (s: string) => document.querySelector<HTMLElement>(`[data-movie-song-${s}]`);
function Host() {
  const [movie, setMovie] = useState(() => setMusicFile(addMedia(newMovie('m', 'Video'), [{ path: '/p/singer.png', media: 'image' }]), '/s/song.flac'));
  state = { movie };
  return <I18nProvider><MovieSong movie={movie} native root="/env" folders={['/models']} limits={{ min: 2, max: 15 }} languages={[{ code: 'en', label: 'English' }]} busy={false} onChange={edit => setMovie(edit)} onPick={() => undefined}/></I18nProvider>;
}
const show = () => { localStorage.setItem('deas.wizards.movie.song.open', 'true'); render(<Host/>); fireEvent.click(document.querySelector('[data-movie-song] summary')!); const d = document.querySelector<HTMLDetailsElement>('[data-movie-song]')!; d.open = true; fireEvent(d, new Event('toggle')); };
const music = () => state.movie.items.find(i => i.kind === 'music')!;

it('takes the lyrics of the file, places them by what is heard and cuts the film to the song', async () => {
  lyrics = '[Verse]\nLights on the water\nRun away';
  show();
  await waitFor(() => expect(music().timed).toContain('Lights on the water'));
  expect(q('untimed')).toBeTruthy();
  await waitFor(() => expect((q('read') as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(q('read')!);
  await waitFor(() => expect(music().timed).toMatch(/^\[00:01\.00\] Lights on the water.*\n\[00:09\.00\] Run away/));
  expect(invoke).toHaveBeenCalledWith('native_movie_song_words', { root: '/env', models: ['/models'], path: '/s/song.flac', language: '', lyrics: 'Lights on the water\nRun away' });
  fireEvent.click(q('cut')!);
  await waitFor(() => expect(songMode(state.movie)).toBe(true));
  const scenes = state.movie.items.filter(i => i.kind === 'segment');
  expect(scenes.reduce((a, s) => a + s.seconds!, 0)).toBeCloseTo(24, 6);
  expect(scenes.every(s => s.inputs?.refs?.[0].path === '/p/singer.png')).toBe(true);
  expect(q('on')).toBeTruthy();
});
it('asks for the small model when the lyrics are known, and says when they are another song\'s', async () => {
  model = null; lyrics = 'Some words'; show();
  await waitFor(() => expect(q('whisper')?.textContent).toContain('1.8 GB'));
  model = 'times'; fireEvent.click(q('whisper')!);
  await waitFor(() => expect(q('read')).toBeTruthy());
  const real = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command: string) => { if (command === 'native_movie_song_words') throw 'MOVIE_SONG_OTHER'; return real(command); });
  fireEvent.click(q('read')!);
  await waitFor(() => expect(q('error')?.textContent).toContain('do not belong to this song'));
});
it('fetches the models only when asked, and shows a readable reason when reading fails', async () => {
  model = null; show();
  await waitFor(() => expect(q('whisper')?.textContent).toContain('3.4 GB'));
  expect(invoke).not.toHaveBeenCalledWith('native_movie_words_setup', expect.anything());
  fireEvent.click(q('whisper')!);
  await waitFor(() => expect(q('read')).toBeTruthy());
  expect(invoke).toHaveBeenCalledWith('native_movie_words_setup', { models: ['/models'], hear: true });
  const real = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command: string) => { if (command === 'native_movie_song_words') throw 'MOVIE_SONG_RUNTIME'; return real(command); });
  fireEvent.click(q('read')!);
  await waitFor(() => expect(q('error')?.textContent).toContain('backend environment'));
  expect(screen.queryByText('MOVIE_SONG_RUNTIME')).toBeNull();
});

it('cuts into as few scenes as possible unless another length is chosen', async () => {
  show();
  expect((q('pace') as HTMLSelectElement).value).toBe('auto');
  await waitFor(() => expect((q('cut') as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(q('cut')!);
  const lengths = () => state.movie.items.filter(i => i.kind === 'segment').map(s => s.seconds!);
  await waitFor(() => expect(lengths()).toHaveLength(2));
  fireEvent.change(q('pace')!, { target: { value: 'fast' } });
  fireEvent.click(q('cut')!);
  await waitFor(() => expect(lengths().length).toBeGreaterThan(3));
  expect(lengths().reduce((a, b) => a + b, 0)).toBeCloseTo(24, 6);
});
