import { invoke } from '@tauri-apps/api/core';
import type { SongMap, SongWord } from './movieSong';

/** Whisper for a song's lyrics: the installed folder's name, and how far a download is. */
export interface WordsStatus { model: string | null; state: string; done: number; total: number; error: string | null }
export const wordsStatus = (models: string[]) => invoke<WordsStatus>('native_movie_words_status', { models });
export const setupWords = (models: string[]) => invoke<WordsStatus>('native_movie_words_setup', { models });
export const cancelWords = () => invoke<void>('native_movie_words_cancel').catch(() => undefined);
/** Tempo, beats, bars and where the sound changes. */
export const songMap = (path: string) => invoke<SongMap>('native_movie_song_map', { path });
/** Lyrics the file carries itself. */
export const songLyrics = (path: string) => invoke<string | null>('native_movie_song_lyrics', { path });
/** The sung words with their times; `language` is empty for automatic. */
export const songWords = (root: string, models: string[], path: string, language: string) => invoke<SongWord[]>('native_movie_song_words', { root, models, path, language });
