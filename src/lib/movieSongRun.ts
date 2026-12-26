import { invoke } from '@tauri-apps/api/core';
import type { SongMap, SongWord } from './movieSong';

/** What reads a song's lyrics here (`times`: places known words, `hear`: hears unknown ones, `whisper`: an older folder that does both), and how far a download is. */
export interface WordsStatus { times: boolean; hear: boolean; whisper: boolean; state: string; done: number; total: number; error: string | null }
export const wordsStatus = (models: string[]) => invoke<WordsStatus>('native_movie_words_status', { models });
export const setupWords = (models: string[], hear: boolean) => invoke<WordsStatus>('native_movie_words_setup', { models, hear });
export const cancelWords = () => invoke<void>('native_movie_words_cancel').catch(() => undefined);
/** Tempo, beats, bars and where the sound changes. */
export const songMap = (path: string) => invoke<SongMap>('native_movie_song_map', { path });
/** Lyrics the file carries itself. */
export const songLyrics = (path: string) => invoke<string | null>('native_movie_song_lyrics', { path });
/** The sung words with their times; `language` is empty for automatic, `lyrics` when the words are not known. */
export const songWords = (root: string, models: string[], path: string, language: string, lyrics: string) => invoke<SongWord[]>('native_movie_song_words', { root, models, path, language, lyrics });
