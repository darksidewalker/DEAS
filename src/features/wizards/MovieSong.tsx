import { useEffect, useRef, useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { usePref } from '../../lib/preferences';
import { setMusicFields } from '../../lib/movieMusic';
import { setWanted, songMode, type MovieManifest } from '../../lib/movieManifest';
import { alignLyrics, applySongCut, cutSong, parseTimed, plainLines, SONG_PACES, timedText, type SongPace } from '../../lib/movieSong';
import { cancelWords, setupWords, songLyrics, songMap, songWords, wordsStatus, type WordsStatus } from '../../lib/movieSongRun';

const KNOWN = ['MOVIE_SONG_LONG', 'MOVIE_SONG_SHORT', 'MOVIE_SONG_READ', 'MOVIE_SONG_WORDS', 'MOVIE_SONG_RUNTIME', 'MOVIE_SONG_MEMORY', 'MOVIE_SONG_OTHER', 'MOVIE_SONG_HEAR', 'MOVIE_MIX_MUSIC', 'MOVIE_MIX_TOOL',
  'MOVIE_WORDS_BUSY', 'MOVIE_WORDS_MISSING', 'MOVIE_WORDS_FOLDER', 'MOVIE_WORDS_NETWORK', 'MOVIE_WORDS_WRITE', 'MOVIE_WORDS_SPACE', 'MOVIE_WORDS_CHECKSUM'];
const isPace = (v: unknown): v is SongPace => typeof v === 'string' && v in SONG_PACES;
export interface MovieSongProps {
  movie: MovieManifest; native: boolean; root?: string;
  /** Model folders: the lyrics models are looked for in `<folder>/lyrics/`, and downloaded into the first one. */
  folders: string[];
  limits?: { min: number; max: number };
  languages: { code: string; label: string }[];
  /** The scenes must not change now (something is being made). */
  busy: boolean;
  onChange: (edit: (m: MovieManifest) => MovieManifest) => void;
  onPick: () => void;
}
/** Movie Maker's music video (UX-22d8): choose a song, have its lyrics read and timed, cut the film into scenes that fit it. */
export function MovieSong({ movie, native, root, folders, limits, languages, busy, onChange, onPick }: MovieSongProps) {
  const { t } = useI18n();
  const music = movie.items.find(i => i.kind === 'music'), path = music?.file, timed = music?.timed ?? '';
  const [open, setOpen] = usePref<boolean>('wizards.movie.song.open', false, (v): v is boolean => typeof v === 'boolean');
  const shown = open || songMode(movie);
  const [pace, setPace] = usePref<SongPace>('wizards.movie.song.pace', 'auto', isPace);
  const [language, setLanguage] = useState('');
  const [status, setStatus] = useState<WordsStatus | null>(null);
  const [working, setWorking] = useState<'' | 'words' | 'cut'>('');
  const [note, setNote] = useState(''), [error, setError] = useState('');
  const latest = useRef(movie); latest.current = movie;
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  const same = (id: string, file: string) => alive.current && latest.current.id === id && latest.current.items.find(i => i.kind === 'music')?.file === file;
  const fail = (e: unknown) => { const code = KNOWN.find(k => String(e instanceof Error ? e.message : e).includes(k)); setError(code ? t(`wizards.movie.song.error.${code}`) : String(e instanceof Error ? e.message : e)); };
  const where = folders.join('\n');
  const loading = status?.state === 'downloading';
  useEffect(() => {
    if (!shown || !native) return;
    let on = true;
    const look = () => wordsStatus(where ? where.split('\n') : []).then(s => { if (on) setStatus(s); }, () => undefined);
    void look();
    const timer = loading ? window.setInterval(look, 1000) : undefined;
    return () => { on = false; window.clearInterval(timer); };
  }, [shown, native, where, loading]);
  useEffect(() => { setNote(''); setError(''); }, [path, movie.id]);
  // Lyrics the file carries itself appear at once; their times still have to be heard.
  useEffect(() => {
    if (!shown || !native || !path || timed) return;
    const id = movie.id;
    songLyrics(path).then(text => { if (text && same(id, path) && !latest.current.items.find(i => i.kind === 'music')?.timed) onChange(m => setMusicFields(m, { timed: text })); }, () => undefined);
  }, [shown, native, path, movie.id]); // eslint-disable-line react-hooks/exhaustive-deps

  // Known lyrics only need their times (one small model); unknown ones have to be heard, too.
  const sung = plainLines(timed), needHear = !sung.length || error === t('wizards.movie.song.error.MOVIE_SONG_HEAR');
  const ready = !!status && (status.times && (!needHear || status.hear) || status.whisper), better = !!status && status.whisper && !(status.times && (!needHear || status.hear));
  const size = ((status?.times ? 0 : 1.8) + (needHear && !status?.hear ? 1.6 : 0)).toFixed(1);
  const fetchModels = async () => {
    setError(''); setStatus(s => s && { ...s, state: 'downloading', done: 0, total: 0 });
    try { const s = await setupWords(folders, needHear); if (alive.current) setStatus(s); }
    catch (e) { if (!alive.current) return; setStatus(s => s && { ...s, state: 'failed' }); if (!String(e).includes('MOVIE_WORDS_CANCELLED')) fail(e); }
  };
  const read = async () => {
    if (!path || !root) return;
    const id = movie.id;
    setError(''); setNote(''); setWorking('words');
    try {
      const words = await songWords(root, folders, path, language, sung.join('\n'));
      if (!same(id, path)) return;
      const known = latest.current.items.find(i => i.kind === 'music')?.timed, r = alignLyrics(words, known);
      if (!r.lines.length) { setNote(t('wizards.movie.song.noWords')); return; }
      onChange(m => setMusicFields(m, { timed: timedText(r.lines) }));
      setNote(t(r.matched ? 'wizards.movie.song.matched' : known?.trim() ? 'wizards.movie.song.otherWords' : 'wizards.movie.song.heard', { lines: String(r.lines.length) }));
    } catch (e) { if (same(id, path)) fail(e); }
    finally { if (alive.current) setWorking(''); }
  };
  const cut = async () => {
    if (!path || !limits) return;
    const id = movie.id;
    if (movie.items.some(i => i.kind === 'segment' && i.state === 'done') && !window.confirm(t('wizards.movie.song.cutMade'))) return;
    setError(''); setNote(''); setWorking('cut');
    try {
      const map = await songMap(path);
      if (!same(id, path)) return;
      const cur = latest.current, file = cur.items.find(i => i.kind === 'music')?.fileSeconds;
      // What the file says and what was decoded can differ by a few frames: the scenes may only use what both have.
      const frames = cutSong({ ...map, seconds: Math.min(map.seconds, file ?? map.seconds) }, SONG_PACES[pace], limits, parseTimed(cur.items.find(i => i.kind === 'music')?.timed));
      const r = applySongCut(cur, frames);
      if ('refused' in r) { setError(t(r.refused === 'locked' ? 'wizards.movie.song.locked' : 'wizards.movie.song.error.MOVIE_SONG_SHORT')); return; }
      onChange(() => setWanted(r.movie, { seconds: undefined, scenes: undefined }));
      setNote(t(map.bpm ? 'wizards.movie.song.cutDone' : 'wizards.movie.song.cutNoBeat', { scenes: String(frames.length), bpm: String(Math.round(map.bpm ?? 0)) }));
    } catch (e) { if (same(id, path)) fail(e); }
    finally { if (alive.current) setWorking(''); }
  };
  const times = parseTimed(timed).length, noPicture = !(movie.media ?? []).some(x => x.media === 'image') && !movie.refmods?.some(r => !r.kinds?.length || r.kinds.some(k => k !== 'audio'));
  return <details className="movie-music-brief" data-movie-song open={shown} onToggle={e => setOpen(e.currentTarget.open)}>
    <summary><strong>{t('wizards.movie.song.title')}</strong></summary>
    <p className="forge-note">{t('wizards.movie.song.intro')}</p>
    <div className="wizards-row movie-button-group">
      <button type="button" className={path ? 'forge-ghost' : 'action-button'} data-movie-song-pick disabled={!native || busy || !!working} onClick={onPick}>{t(path ? 'wizards.movie.song.change' : 'wizards.movie.song.pick')}</button>
      {path && <span className="forge-note wizards-name" title={path} data-movie-song-file>{path.split(/[\\/]/).pop()}</span>}
    </div>
    {path && <>
      <label className="forge-field"><span>{t('wizards.movie.song.lyrics')}</span>
        <textarea data-movie-song-lyrics rows={6} maxLength={20000} value={timed} disabled={!!working} placeholder={t('wizards.movie.song.lyricsPlaceholder')} onChange={e => onChange(m => setMusicFields(m, { timed: e.target.value }))}/></label>
      {!!timed.trim() && !times && <p className="forge-note" data-movie-song-untimed>{t('wizards.movie.song.untimed')}</p>}
      <div className="wizards-row movie-button-group">
        {status && (!ready || better) && !loading && <button type="button" className={ready ? 'forge-ghost' : 'action-button'} data-movie-song-whisper disabled={!folders.length} title={folders.length ? undefined : t('wizards.movie.song.error.MOVIE_WORDS_FOLDER')} onClick={() => void fetchModels()}>{t('wizards.movie.song.getModels', { size })}</button>}
        {!loading && ready && <button type="button" className={times ? 'forge-ghost' : 'action-button'} data-movie-song-read disabled={!native || !root || !!working} onClick={() => void read()}>{t(working === 'words' ? 'wizards.movie.song.reading' : times ? 'wizards.movie.song.readAgain' : 'wizards.movie.song.read')}</button>}
        {loading && <><span className="forge-note" role="status" data-movie-song-loading>{t('wizards.movie.song.loading', { percent: String(status.total ? Math.floor(status.done / status.total * 100) : 0) })}</span>
          <button type="button" className="forge-ghost" data-movie-song-whisper-stop onClick={() => void cancelWords()}>{t('wizards.movie.plan.cancel')}</button></>}
        {!loading && ready && needHear && <label className="forge-note">{t('wizards.movie.song.language')} <select data-movie-song-language value={language} disabled={!!working} onChange={e => setLanguage(e.target.value)}>
          <option value="">{t('wizards.movie.song.languageAuto')}</option>{languages.filter(l => l.code.length <= 3).map(l => <option key={l.code} value={l.code}>{l.label}</option>)}</select></label>}
      </div>
      {status && (!ready || better) && !loading && <p className="forge-note" data-movie-song-whisper-note>{t('wizards.movie.song.modelsNote')}</p>}
      <div className="wizards-row movie-button-group">
        <label className="forge-note">{t('wizards.movie.song.pace')} <select data-movie-song-pace value={pace} disabled={!!working} onChange={e => { if (isPace(e.target.value)) setPace(e.target.value); }}>
          {(Object.keys(SONG_PACES) as SongPace[]).map(p => <option key={p} value={p}>{t(`wizards.movie.song.pace.${p}`, { seconds: String(p === 'auto' ? limits?.max ?? 15 : SONG_PACES[p]) })}</option>)}</select></label>
        <button type="button" className={times || songMode(movie) ? 'action-button' : 'forge-ghost'} data-movie-song-cut disabled={!native || !limits || busy || !!working} onClick={() => void cut()}>{t(working === 'cut' ? 'wizards.movie.song.cutting' : songMode(movie) ? 'wizards.movie.song.cutAgain' : 'wizards.movie.song.cut')}</button>
      </div>
      {noPicture && <p className="forge-note" data-movie-song-picture>{t('wizards.movie.song.needPicture')}</p>}
      {songMode(movie) && <p className="forge-note" data-movie-song-on>{t('wizards.movie.song.on')}</p>}
    </>}
    {note && <p className="forge-note" role="status" data-movie-song-note>{note}</p>}
    {error && <p className="error-message" role="alert" data-movie-song-error>{error}</p>}
  </details>;
}
