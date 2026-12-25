import { useCallback, useEffect, useRef, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { readH3Session } from '../../lib/jobs';
import { isRefinable, type RefinableClip } from '../../lib/clipRefine';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { useI18n } from '../../i18n/I18nProvider';

/** What Generate would finish a clip with right now (its Post-Processing settings), and how to start it. */
export interface ClipRefineSetup {
  /** The finish in words, e.g. *Hi-Res Regenerate 2K*. */
  finish: string;
  /** Size of the result for a draft of this size. */
  size: (width: number, height: number) => { width: number; height: number };
  /** Why it cannot run for this clip ('' = it can). */
  problem: (clip: RefinableClip) => string;
  /** Reference pictures set in Generate, offered to a clip that was made with references. */
  references?: number;
  /** Submits the pass; false when it did not start (Generate shows the reason). */
  run: (clip: RefinableClip, prompt: string, useReferences: boolean) => Promise<boolean>;
}

/**
 * Refine a saved clip: pick a finished clip of this session and run only the finish on it, as often as wanted — the saved draft is never
 * changed. It does not touch the plan's own source or steps.
 */
export function ContinuityRefine({ endpoint, session, running, setup, onDelete }: { endpoint?: string; session: string; running: boolean; setup: ClipRefineSetup; /** Kept drafts only: a clip of a Continuity chain is never deleted here. */ onDelete?: (clip: RefinableClip) => Promise<void> }) {
  const { t } = useI18n();
  // Folded until asked for: opening Continuity alone never reads the backend's clips.
  const [open, setOpen] = useState(false);
  const [clips, setClips] = useState<RefinableClip[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [id, setId] = useState('');
  const [prompt, setPrompt] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [started, setStarted] = useState(false);
  const [useReferences, setUseReferences] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const request = useRef(0);
  const read = useCallback(() => {
    const token = ++request.current;
    setFailed(false);
    if (!isTauri() || !endpoint) { setClips([]); return; }
    readH3Session(endpoint, session).then(
      r => { if (token === request.current) setClips((Array.isArray(r?.clips) ? r.clips : []).filter(isRefinable)); },
      () => { if (token === request.current) { setClips([]); setFailed(true); } });
  }, [endpoint, session]);
  useEffect(() => { setClips(null); setId(''); setPrompt(''); setError(''); setStarted(false); if (open) read(); return () => { request.current += 1; }; }, [read, open]);
  // A finished step adds a clip: the list follows it.
  const was = useRef(running);
  useEffect(() => { if (was.current && !running && open) read(); was.current = running; }, [running, read, open]);
  const clip = clips?.find(c => c.clipId === id);
  const megabytes = (bytes: number) => `${Math.max(1, Math.round(bytes / 1024 ** 2))} MB`;
  // A draft is picked by what it shows; the clip id only tells two alike apart.
  const label = (c: RefinableClip) => `${onDelete && c.prompt?.trim() ? `${c.prompt.trim().replace(/\s+/g, ' ').slice(0, 40)} · ` : ''}${c.clipId.slice(0, 8)} · ${(c.frames / 24).toFixed(2)} s · ${c.width} × ${c.height}${onDelete && c.bytes ? ` · ${megabytes(c.bytes)}` : ''}${c.completed ? ` · ${new Date(c.completed / 1e6).toLocaleString()}` : ''}`;
  const remove = async () => {
    if (!clip || !onDelete) return;
    setBusy(true); setError(''); setStarted(false);
    try { await onDelete(clip); setId(''); setPrompt(''); }
    catch (e) { setError(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(false); read(); }
  };
  const problem = clip ? setup.problem(clip) : '';
  const size = clip && setup.size(clip.width, clip.height);
  const run = async () => {
    if (!clip || problem || busy || running) return;
    setBusy(true); setError(''); setStarted(false);
    try { if (await setup.run(clip, prompt, clip.modeFamily === 'ref2va' && useReferences && !!setup.references)) setStarted(true); else setError(t('studio.run.cont.refine.notStarted')); }
    catch (e) { setError(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(false); }
  };
  return <section className="wb-cont-refine" data-cont-refine aria-label={t('studio.run.cont.refine.title')}>
    <button type="button" className="wb-dock-action" data-cont-refine-open aria-expanded={open} onClick={() => setOpen(o => !o)}>{t(onDelete ? 'studio.drafts.open' : 'studio.run.cont.refine.title')} …</button>
    {open && <>
    <p className="media-help">{t(onDelete ? 'studio.drafts.openHint' : 'studio.run.cont.refine.hint')}</p>
    <div className="wb-option-row">
      <select data-cont-refine-clip aria-label={t('studio.run.cont.refine.clip')} value={clip ? id : ''} disabled={busy || !clips?.length}
        onChange={e => { const next = clips?.find(c => c.clipId === e.target.value); setId(next?.clipId ?? ''); setPrompt(next?.prompt ?? ''); setError(''); setStarted(false); setDeleting(false); }}>
        <option value="">{t(clips === null ? 'studio.run.cont.loadingSources' : clips.length ? 'studio.run.cont.refine.choose' : onDelete ? 'studio.drafts.none' : 'studio.run.cont.refine.none')}</option>
        {clips?.map(c => <option key={c.clipId} value={c.clipId}>{label(c)}</option>)}
      </select>
      <button type="button" className="wb-dock-action" data-cont-refine-reload disabled={busy || !endpoint} onClick={read}>{t('studio.run.cont.refine.reload')}</button>
    </div>
    {failed && <small role="alert">{t('studio.run.cont.sourceFailed')}</small>}
    {clip && <>
      <label className="wb-option"><span>{t('studio.run.cont.refine.prompt')}</span>
        <textarea data-cont-refine-prompt rows={3} maxLength={16384} value={prompt} disabled={busy} onChange={e => setPrompt(e.target.value)}/>
        <small>{t(clip.modeFamily === 'ref2va' ? 'studio.run.cont.refine.promptRefs' : 'studio.run.cont.refine.promptHint')}</small></label>
      {clip.modeFamily === 'ref2va' && !!setup.references && <label className="wb-option-row"><input type="checkbox" data-cont-refine-references checked={useReferences} disabled={busy} onChange={e => setUseReferences(e.target.checked)}/>{t('studio.run.cont.refine.references', { count: String(setup.references) })}</label>}
      <p className="media-help" data-cont-refine-finish>{t('studio.run.cont.refine.finish', { finish: setup.finish, size: `${size!.width} × ${size!.height}` })}</p>
      {problem && <p role="status" className="media-help" data-cont-refine-problem>{problem}</p>}
      <button type="button" className="wb-dock-action" data-cont-refine-run disabled={busy || running || !!problem} onClick={() => void run()}>{t('studio.run.cont.refine.run')}</button>
      {onDelete && <button type="button" className="wb-dock-action" data-draft-delete disabled={busy || running} onClick={() => setDeleting(true)}>{t('studio.drafts.delete')}</button>}
      {deleting && <ConfirmDialog focusCancel message={t('studio.drafts.deleteAsk', { size: megabytes(clip.bytes ?? 0) })} onDone={accepted => { setDeleting(false); if (accepted) void remove(); }}/>}
    </>}
    {started && <p role="status" className="media-help" data-cont-refine-started>{t('studio.run.cont.refine.started')}</p>}
    {error && <p role="alert" className="error-message" data-cont-refine-error>{error}</p>}
    </>}
  </section>;
}
