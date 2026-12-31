import { useEffect, useRef, useState, type ReactNode } from 'react';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import type { RefModEntry } from '../../lib/jobs';
import { logMovieNotice } from '../../lib/movieStoryRun';
import { assignMovieRefmod, movieCast, MOVIE_LIMITS, setMovieRefmods, setSceneRefmods, type MovieManifest, type SceneRefMod } from '../../lib/movieManifest';
import { useDialogBackdropClose } from '../../components/useDialogBackdropClose';
import '../studio/continuity-overlay.css';
import { MoviePanel } from './MoviePanel';

export interface MovieRefModsProps { value: readonly SceneRefMod[]; onChange: (list: SceneRefMod[]) => void; /** Reads the saved RefMods; missing without a backend. */ library?: () => Promise<RefModEntry[]> }
/** RefMods every MiniMax H3 scene of the movie gets: the same row (strength, what it is) Generate's References holds. */
export function MovieRefMods({ value, onChange, library }: MovieRefModsProps) {
  const { t } = useI18n();
  const [entries, setEntries] = useState<RefModEntry[] | null>(null), [error, setError] = useState('');
  const read = () => { setError(''); library?.().then(list => {
    setEntries(list);
    if (value.some(r => !r.kinds)) onChange(value.map(r => { const kinds = r.kinds ?? list.find(e => e.name === r.name)?.kinds; return kinds ? { ...r, kinds } : r; }));
  }, e => setError(String(e instanceof Error ? e.message : e))); };
  const row = (n: number, patch: Partial<SceneRefMod>) => onChange(value.map((r, k) => k === n ? { ...r, ...patch } : r));
  const free = (entries ?? []).filter(e => !value.some(r => r.name === e.name));
  return <div data-movie-refmods>
    <strong className="movie-subtitle">{t('studio.run.video.refmods')} · {`${value.length}/${MOVIE_LIMITS.refmods}`}</strong>
    <p className="forge-note">{t('wizards.movie.refmods.hint')}</p>
    <div className="wizards-row movie-button-group">
      {entries === null ? <button type="button" className="forge-ghost" data-movie-refmods-read disabled={!library} onClick={read}>{t('studio.run.video.refmodsRead')}</button>
        : !entries.length ? <span className="forge-note" data-movie-refmods-none>{t('studio.run.video.refmodsNone')}</span>
        : <select data-movie-refmod-add aria-label={t('studio.run.video.refmodAdd')} value="" disabled={!free.length || value.length >= MOVIE_LIMITS.refmods}
          onChange={e => { const x = free.find(y => y.name === e.target.value); if (x) onChange([...value, { name: x.name, strength: 1, description: (x.description ?? '').slice(0, MOVIE_LIMITS.refmodText), kinds: x.kinds }]); }}>
          <option value="">{t('studio.run.video.refmodAdd')}</option>{free.map(e => <option key={e.name} value={e.name}>{e.name} ({e.kinds.join(' + ')})</option>)}</select>}
    </div>
    {value.map((r, n) => <div key={r.name} className="wizards-row" data-movie-refmod={r.name}>
      <span className="forge-note wizards-name" title={r.name}>{r.name}</span>
      <input type="number" aria-label={t('studio.run.video.refStrengthOf', { name: r.name })} data-movie-refmod-strength min={0.05} max={1} step={0.05} value={r.strength} onChange={e => row(n, { strength: Math.min(1, Math.max(0.05, Number(e.target.value) || 1)) })}/>
      <input type="text" aria-label={t('studio.run.video.refmodDescriptionOf', { name: r.name })} data-movie-refmod-description maxLength={MOVIE_LIMITS.refmodText} placeholder={t('studio.run.video.refmodDescription')} value={r.description} onChange={e => row(n, { description: e.target.value })}/>
      <button type="button" className="movie-x" data-movie-refmod-remove aria-label={t('studio.run.video.removeRef', { name: r.name })} title={t('studio.run.video.removeRef', { name: r.name })} onClick={() => onChange(value.filter((_, k) => k !== n))}>✕</button>
    </div>)}
    {error && <p className="error-message" role="alert">{error}</p>}
  </div>;
}

type ChangeMovie = (edit: (movie: MovieManifest) => MovieManifest) => void;

const limit = 256; // The existing identityRefmods manifest limit.
/** Main's `MovieNotice` union has no RefMod operations yet; the shared log is called with the raw operation string. */
const notice = logMovieNotice as (operation: string) => void;

function selectedRefMods(movie: MovieManifest) {
  const sceneRows = movie.items.flatMap(scene => (scene.inputs?.refmods ?? []).map(row => ({ scene, row })));
  let cast = movie.cast ?? movie.characters ?? [];
  let conflict = false;
  try { cast = movieCast(movie); } catch { conflict = true; }
  const names = new Set([
    ...(movie.identityRefmods ?? []).map(row => row.name),
    ...(movie.refmods ?? []).map(row => row.name),
    ...cast.flatMap(person => person.refmods ?? []),
    ...sceneRows.map(({ row }) => row.name),
  ]);
  const rows = [...names].map(name => {
    const identity = movie.identityRefmods?.find(row => row.name === name);
    const global = movie.refmods?.find(row => row.name === name);
    const scenes = sceneRows.filter(({ row }) => row.name === name);
    const owner = cast.find(person => person.refmods?.includes(name));
    return { name, identity, global, scenes, owner, row: global ?? identity ?? scenes[0]?.row ?? { name, strength: 1, description: '' } };
  });
  return { rows, cast, conflict };
}

function RefModArt({ src, name }: { src?: string; name: string }) {
  const [failed, setFailed] = useState(false);
  return <span className="movie-media-art">{src && !failed
    ? <img src={src} alt={name} loading="lazy" draggable={false} onError={() => setFailed(true)}/>
    : <span aria-hidden="true" data-movie-refmod-placeholder>◇</span>}</span>;
}

function RefModPicker({ children, add, onClose }: { children: ReactNode; add: ReactNode; onClose: () => void }) {
  const { t } = useI18n();
  const dialog = useRef<HTMLDialogElement>(null);
  const backdrop = useDialogBackdropClose(onClose);
  useEffect(() => {
    const el = dialog.current!;
    el.showModal();
    return () => { if (el.open) el.close(); };
  }, []);
  const title = t('studio.run.video.refmods');
  return <dialog ref={dialog} {...backdrop} className="continuity-overlay movie-refmod-picker" aria-label={title}
    onCancel={event => { event.preventDefault(); onClose(); }}>
    <header className="continuity-overlay-header"><h2>{title}</h2><button type="button" onClick={onClose}>{t('studio.close')}</button></header>
    <div className="continuity-overlay-body movie-refmod-library">{children}</div>
    <footer>{add}</footer>
  </dialog>;
}

/** Supplies RefMod controls to the same grid and settings panel used by the film's media. */
export function useMovieRefMods({ movie, onChange, library, endpoint, native, enabled, open, onOpen }: {
  movie: MovieManifest; onChange: ChangeMovie; library?: () => Promise<RefModEntry[]>; endpoint?: string; native: boolean; enabled: boolean; open?: string; onOpen: (name?: string) => void;
}) {
  const { t } = useI18n();
  const [picker, setPicker] = useState<{ movie: string; entries?: RefModEntry[]; error?: string }>();
  const [checked, setChecked] = useState<string[]>([]);
  const [thumbnails, setThumbnails] = useState<ReadonlyMap<string, string>>(() => new Map());
  const { rows, cast, conflict } = selectedRefMods(movie);
  const selected = rows.find(row => row.name === open);
  const namesKey = JSON.stringify(rows.map(row => row.name));
  useEffect(() => {
    setThumbnails(new Map());
    const names: string[] = JSON.parse(namesKey);
    if (!native || !names.length) return;
    let current = true;
    const load = async () => {
      for (let offset = 0; offset < names.length && current; offset += 128) {
        const paths = await invoke<Record<string, string>>('native_movie_refmod_thumbnails', { baseUrl: endpoint, names: names.slice(offset, offset + 128) });
        if (current && paths) setThumbnails(previous => new Map([...previous, ...Object.entries(paths)]));
      }
    };
    void load().catch(() => { if (current) notice('refmod-thumbnail-failed'); });
    return () => { current = false; };
  }, [endpoint, namesKey, native]);

  const addOne = (m: MovieManifest, entry: RefModEntry): MovieManifest => {
    if (selectedRefMods(m).rows.some(row => row.name === entry.name)) return m;
    return { ...m, identityRefmods: [...m.identityRefmods ?? [], { name: entry.name, strength: 1, kinds: entry.kinds,
      description: (entry.description ?? '').slice(0, MOVIE_LIMITS.refmodText) }] };
  };
  const showPicker = () => {
    if (!library) return;
    const request = { movie: movie.id };
    setChecked([]);
    setPicker(request);
    void library().then(entries => {
      setPicker(current => current === request ? { ...request, entries } : current);
    }, error => {
      notice('refmod-library-failed');
      setPicker(current => current === request ? { ...request, error: error instanceof Error ? error.message : String(error) } : current);
    });
  };
  const available = (picker?.entries ?? []).filter(entry => entry.kinds.every(kind => kind === 'image' || kind === 'video') && !rows.some(row => row.name === entry.name));
  const remaining = limit - new Set([...(movie.identityRefmods ?? []).map(row => row.name), ...cast.flatMap(person => person.refmods ?? [])]).size;
  const fields = (row: SceneRefMod, write: (row: SceneRefMod) => void) => <>
    <label className="forge-field"><span>{t('studio.run.video.refStrengthOf', { name: row.name })}</span>
      <input type="number" data-movie-refmod-strength min={0.05} max={1} step={0.05} value={row.strength}
        onChange={event => write({ ...row, strength: Math.min(1, Math.max(0.05, Number(event.target.value) || 1)) })}/></label>
    <label className="forge-field"><span>{t('studio.run.video.refmodDescriptionOf', { name: row.name })}</span>
      <input type="text" maxLength={MOVIE_LIMITS.refmodText} value={row.description} onChange={event => write({ ...row, description: event.target.value })}/></label>
  </>;
  const remove = (name: string) => {
    onChange(m => {
      const next = assignMovieRefmod(m, name);
      if (next.items.some(scene => scene.locked && (next.refmods?.some(row => row.name === name) || scene.inputs?.refmods?.some(row => row.name === name)))) {
        throw new Error('Unlock the scene before removing its RefMod.');
      }
      const filtered = setMovieRefmods(next, (next.refmods ?? []).filter(row => row.name !== name));
      return { ...next.items.reduce((draft, scene) => scene.inputs?.refmods?.some(row => row.name === name)
        ? setSceneRefmods(draft, scene.id, scene.inputs.refmods.filter(row => row.name !== name)) : draft, filtered),
        identityRefmods: next.identityRefmods?.filter(row => row.name !== name) };
    });
  };
  const title = t('wizards.movie.refmods.add');
  return {
    add: enabled ? <button type="button" className="action-button" data-movie-refmods-read disabled={!library} onClick={showPicker}>{title}</button> : null,
    tiles: rows.map(({ name, owner, row, global, scenes }) => {
      const thumbnail = thumbnails.get(name);
      return <li key={`refmod:${name}`} className={`library-card movie-media-card${selected?.name === name ? ' is-selected' : ''}`} data-movie-refmod={name}>
        <button type="button" className="movie-media-main movie-refmod-main" data-movie-refmod-open={name} onClick={() => onOpen(name)}>
          <RefModArt key={thumbnail ?? ''} src={thumbnail ? convertFileSrc(thumbnail) : undefined} name={name}/>
          <span className="movie-media-caption"><strong className="wizards-name">{name}</strong>
            <span className="movie-media-note">{owner?.name ?? t('wizards.movie.identity.unassigned')} · {row.strength}</span>
            {(global || scenes.length > 0) && <span className="movie-media-used">{global ? t('wizards.movie.refmods.global') : scenes.map(({ scene }) => scene.title).join(', ')}</span>}
          </span>
        </button>
      </li>;
    }),
    dialogs: <>
      {picker?.movie === movie.id && <RefModPicker onClose={() => setPicker(undefined)}
        add={<button type="button" className="action-button" data-movie-refmod-add disabled={!checked.length || checked.length > remaining} onClick={() => {
          onChange(m => available.filter(entry => checked.includes(entry.name)).reduce(addOne, m));
          setPicker(undefined);
        }}>{title}</button>}>
        {picker.error ? <p className="error-message" role="alert">{picker.error}</p> : !picker.entries
          ? <p className="forge-note" role="status">{t('wizards.movie.refmods.loading')}</p> : !available.length
          ? <p className="forge-note">{t('wizards.movie.refmods.none')}</p> : available.map(entry => <label className="movie-check" key={entry.name}>
            <input type="checkbox" checked={checked.includes(entry.name)} disabled={checked.length >= remaining && !checked.includes(entry.name)}
              onChange={event => setChecked(event.target.checked ? [...checked, entry.name] : checked.filter(name => name !== entry.name))}/>{entry.name}
          </label>)}
      </RefModPicker>}
      {selected && <MoviePanel kind="media" title={selected.name} onClose={() => onOpen()}>
        <div className="wizards-step" data-movie-refmod-settings>
          <label className="forge-field"><span>{t('wizards.movie.identity.owner')}</span>
            <select data-movie-identity-refmod={selected.name} value={selected.owner?.id ?? ''} disabled={conflict}
              onChange={event => { const id = event.target.value; onChange(m => assignMovieRefmod(m, selected.name, id || undefined)); }}>
              <option value="">{t('wizards.movie.identity.unassigned')}</option>
              {cast.map(person => <option key={person.id} value={person.id} disabled={person.id !== selected.owner?.id && (person.refmods?.length ?? 0) >= MOVIE_LIMITS.refmods}>{person.name}</option>)}
            </select>
          </label>
          {selected.global ? <><strong>{t('wizards.movie.refmods.global')}</strong>{fields(selected.global, row =>
            onChange(m => setMovieRefmods(m, (m.refmods ?? []).map(old => old.name === row.name ? row : old))))}</> :
            (selected.identity || selected.owner || !selected.scenes.length) && fields(selected.identity ?? selected.row, row => onChange(m => ({ ...m,
              identityRefmods: m.identityRefmods?.some(old => old.name === row.name)
                ? m.identityRefmods.map(old => old.name === row.name ? row : old) : [...m.identityRefmods ?? [], row],
            })))}
          {selected.scenes.map(({ scene, row }) => <fieldset disabled={scene.locked} key={scene.id}><legend>{scene.title}</legend>{fields(row, updated =>
            onChange(m => setSceneRefmods(m, scene.id, (m.items.find(item => item.id === scene.id)?.inputs?.refmods ?? []).map(old => old.name === updated.name ? updated : old))))}</fieldset>)}
          <button type="button" className="forge-ghost danger" data-movie-refmod-remove onClick={() => remove(selected.name)}>{t('studio.run.video.removeRef', { name: selected.name })}</button>
        </div>
      </MoviePanel>}
    </>,
  };
}
