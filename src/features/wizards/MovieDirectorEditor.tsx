import { useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { assignMovieIdentity, movieCast, lockMovieLine, reviseItem, MOVIE_SCRIPT_SHOTS, MOVIE_SCRIPT_END, type MovieScriptShot, type MovieDialogue, type MovieItem, type MovieManifest } from '../../lib/movieManifest';

import { migrateMovieScript, scriptShotsOf } from '../../lib/movieScript';

type ChangeMovie = (edit: (movie: MovieManifest) => MovieManifest) => void;
type ScriptedLine = MovieDialogue & { voiceover?: boolean };

export function MovieIdentities({ movie, onChange }: { movie: MovieManifest; onChange: ChangeMovie }) {
  const { t } = useI18n();
  const [name, setName] = useState('');
  let cast = movie.cast ?? movie.characters ?? [];
  let conflict = '';
  try { cast = movieCast(movie); } catch (e) { conflict = String(e instanceof Error ? e.message : e); }
  return <details>
    <summary className="forge-note">{t('wizards.movie.identity.cast')}</summary>
    {conflict && <p role="alert">{conflict}</p>}
    <ul>{cast.map(person => <li key={person.id}>{person.name}</li>)}</ul>
    <label className="forge-field"><span>{t('wizards.movie.identity.name')}</span>
      <input data-movie-identity-name maxLength={80} value={name} onChange={event => setName(event.target.value)}/>
    </label>
    <button type="button" className="forge-ghost" data-movie-identity-add disabled={!name.trim() || cast.length >= 32 || !!conflict}
      onClick={() => {
        const label = name.trim();
        onChange(m => ({ ...m, characters: undefined, cast: [...movieCast(m), { id: crypto.randomUUID(), name: label }] }));
        setName('');
      }}>{t('wizards.movie.identity.add')}</button>
  </details>;
}

export function MovieMediaIdentity({ movie, path, onChange }: { movie: MovieManifest; path: string; onChange: ChangeMovie }) {
  const { t } = useI18n();
  const cast = movie.cast?.length ? movie.cast : movie.characters ?? [];
  if (!cast.length) return null;
  return <label className="forge-field"><span>{t('wizards.movie.identity.owner')}</span>
    <select data-movie-media-owner value={movie.media?.find(file => file.path === path)?.characterId ?? ''}
      onChange={event => { const id = event.target.value; onChange(m => assignMovieIdentity(m, path, id || undefined)); }}>
      <option value="">{t('wizards.movie.identity.unassigned')}</option>
      {cast.map(person => <option key={person.id} value={person.id}>{person.name}</option>)}
    </select>
  </label>;
}

export function MovieDialogueEditor({ movie, scene, onChange }: { movie: MovieManifest; scene: MovieItem; onChange: ChangeMovie }) {
  const { t } = useI18n();
  const lines = (scene.dialogue ?? []) as ScriptedLine[];
  const shots = scriptShotsOf(scene);
  const editShots = (update: (shots: MovieScriptShot[]) => MovieScriptShot[]) => onChange(m => {
    const current = m.items.find(item => item.id === scene.id);
    return !current?.scripted || current.locked ? m : reviseItem(m, scene.id, { scriptShots: update(scriptShotsOf(current)) });
  });
  const patchShot = (id: string, patch: Partial<MovieScriptShot>) =>
    editShots(rows => rows.map(shot => shot.id === id ? { ...shot, ...patch } : shot));
  const inherited = new Set(scene.inputs?.refs?.flatMap(ref => ref.media === 'audio' ? [] : movie.media?.find(file => file.path === ref.path)?.characterId ?? []));
  const edit = (operation: (lines: MovieDialogue[]) => MovieDialogue[]) => onChange(m => {
    const current = m.items.find(item => item.id === scene.id);
    return !current?.scripted || current.locked ? m : reviseItem(m, scene.id, { dialogue: operation(current.dialogue ?? []) });
  });
  const patch = (id: string, value: Partial<ScriptedLine>) => edit(rows => rows.map(line => line.id === id && !line.locked ? { ...line, ...value } as ScriptedLine : line) as MovieDialogue[]);
  const move = (id: string, offset: number) => edit(rows => {
    const at = rows.findIndex(line => line.id === id);
    if (at < 0) return rows;
    const shot = rows[at].shotId ?? shots[0].id;
    const targets = rows.flatMap((line, n) => (line.shotId ?? shots[0].id) === shot ? [n] : []);
    const target = targets[targets.indexOf(at) + offset];
    if (target === undefined) return rows;
    const reordered = [...rows];
    [reordered[at], reordered[target]] = [reordered[target], reordered[at]];
    return reordered;
  });
  return <details open={scene.scripted}>
    <summary className="forge-note">{t('wizards.movie.identity.dialogue')}</summary>
    <label className="forge-note movie-check">
      <input type="checkbox" data-movie-scripted checked={!!scene.scripted} disabled={!!scene.locked || lines.some(line => line.locked)}
        onChange={event => {
          const enabled = event.target.checked;
          onChange(m => {
            const current = m.items.find(item => item.id === scene.id);
            if (!current || current.locked || current.dialogue?.some(line => line.locked)) return m;
            return reviseItem(m, scene.id, enabled ? migrateMovieScript(current, m.cast ?? [], () => crypto.randomUUID())
              : { scripted: undefined, dialogue: current.dialogue?.filter(line => line.line.trim()) });
          });
        }}/> {t('wizards.movie.identity.enable')}
    </label>
    {scene.scripted && shots.map((shot, n) => {
      const shown = shot.characters ?? (n === 0 ? [...inherited] : []);
      const hasDialogue = lines.some(line => (line.shotId ?? shots[0].id) === shot.id);
      return <div key={shot.id} data-movie-script-shot={shot.id}>
        <strong className="movie-subtitle">{t('wizards.movie.identity.shot', { n: String(n + 1) })}</strong>
        <label className="forge-field"><span>{t('wizards.movie.identity.shotTime')}</span>
          <input data-movie-script-shot-time type="number" step={0.001} min={0} max={MOVIE_SCRIPT_END} value={shot.at} disabled={!!scene.locked || n === 0}
            onChange={event => { const at = event.target.valueAsNumber; if (at >= 0 && at <= MOVIE_SCRIPT_END) patchShot(shot.id, { at }); }}/>
        </label>
        {scene.scriptShots && <label className="forge-field"><span>{t('wizards.movie.identity.shotAction')}</span>
          <textarea data-movie-script-shot-action rows={3} maxLength={7000} value={shot.action} disabled={!!scene.locked}
            onChange={event => patchShot(shot.id, { action: event.target.value })}/>
        </label>}
        {!!movie.cast?.length && <fieldset disabled={!!scene.locked}><legend>{t('wizards.movie.identity.shotCast')}</legend>
          {movie.cast.map(person => <label key={person.id} className="movie-check">
            <input type="checkbox" checked={shown.includes(person.id)} onChange={event =>
              patchShot(shot.id, { characters: event.target.checked ? [...shown, person.id] : shown.filter(id => id !== person.id) })}/>
            {person.name}
          </label>)}
        </fieldset>}
        {n > 0 && <button type="button" className="forge-ghost" disabled={!!scene.locked || hasDialogue}
          onClick={() => editShots(rows => rows.filter(row => row.id !== shot.id))}>{t('wizards.movie.identity.shotRemove')}</button>}
      </div>;
    })}
    {scene.scripted && <button type="button" className="forge-ghost" data-movie-script-shot-add
      disabled={!!scene.locked || shots.length >= MOVIE_SCRIPT_SHOTS || (scene.seconds ?? 0) - shots.at(-1)!.at <= 0.001}
      onClick={() => editShots(rows => [...rows, { id: crypto.randomUUID(),
        at: Math.floor((rows.at(-1)!.at + (scene.seconds ?? 0)) * 500) / 1000, action: '', characters: [] }])}>{t('wizards.movie.identity.shotAdd')}</button>}
    {scene.scripted && lines.map(line => {
      const id = line.id!;
      const disabled = !!scene.locked || !!line.locked;
      const shotId = line.shotId ?? shots[0].id;
      const shotLines = lines.filter(row => (row.shotId ?? shots[0].id) === shotId);
      const index = shotLines.indexOf(line);
      return <div key={id} data-movie-script-line={id}>
        {shots.length > 1 && <label className="forge-field"><span>{t('wizards.movie.identity.lineShot')}</span>
          <select data-movie-script-line-shot value={shotId} disabled={disabled}
            onChange={event => patch(id, { shotId: event.target.value })}>
            {shots.map((shot, n) => <option key={shot.id} value={shot.id}>{t('wizards.movie.identity.shot', { n: String(n + 1) })}</option>)}
          </select>
        </label>}
        <label className="forge-note movie-check"><input type="checkbox" data-movie-script-voiceover checked={!!line.voiceover} disabled={disabled}
          onChange={event => patch(id, { voiceover: event.target.checked ? true : undefined })}/> {t('wizards.movie.identity.voiceover')}</label>
        <label className="forge-field"><span>{t('wizards.movie.identity.speaker')}</span>
          <select data-movie-script-speaker value={line.characterId ?? ''} disabled={disabled}
            onChange={event => {
              const person = movie.cast?.find(item => item.id === event.target.value);
              patch(id, { characterId: person?.id, speaker: person?.name ?? line.speaker });
            }}>
            <option value="">{t('wizards.movie.identity.unassigned')}</option>
            {movie.cast?.map(person => <option key={person.id} value={person.id}>{person.name}</option>)}
          </select>
        </label>
        <label className="forge-field"><span>{t('wizards.movie.identity.language')}</span>
          <input data-movie-script-language maxLength={40} disabled={disabled} value={line.language ?? 'English'} onChange={event => patch(id, { language: event.target.value })}/>
        </label>
        <label className="forge-field"><span>{t('wizards.movie.identity.line')}</span>
          <textarea data-movie-script-words rows={2} maxLength={1000} disabled={disabled} value={line.line} onChange={event => patch(id, { line: event.target.value })}/>
        </label>
        <div className="wizards-row">
          <label className="forge-note movie-check"><input type="checkbox" data-movie-script-lock disabled={scene.locked} checked={!!line.locked}
            onChange={event => { const locked = event.target.checked; onChange(m => lockMovieLine(m, scene.id, id, locked)); }}/> {t('wizards.movie.identity.lock')}</label>
          <button type="button" data-movie-script-up className="forge-ghost" disabled={!!scene.locked || index === 0} onClick={() => move(id, -1)}>{t('wizards.movie.identity.up')}</button>
          <button type="button" data-movie-script-down className="forge-ghost" disabled={!!scene.locked || index === shotLines.length - 1} onClick={() => move(id, 1)}>{t('wizards.movie.identity.down')}</button>
          <button type="button" data-movie-script-remove className="forge-ghost" disabled={disabled} onClick={() => edit(rows => rows.filter(row => row.id !== id))}>{t('wizards.movie.identity.remove')}</button>
        </div>
      </div>;
    })}
    {scene.scripted && <button type="button" className="forge-ghost" data-movie-script-add disabled={!!scene.locked || lines.length >= 32}
      onClick={() => {
        const person = movie.cast?.[0];
        edit(rows => [...rows, { id: crypto.randomUUID(), speaker: person?.name ?? 'Voice-over', characterId: person?.id, line: '', language: 'English' }]);
      }}>{t('wizards.movie.identity.addLine')}</button>}
  </details>;
}
