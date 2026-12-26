import { useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { RefModEntry } from '../../lib/jobs';
import { MOVIE_LIMITS, type SceneRefMod } from '../../lib/movieManifest';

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
