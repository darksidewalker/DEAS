import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useI18n } from '../../i18n/I18nProvider';
import { dialMakeStatus, readDialMakeModels, submitDialMake, type DialMakeState } from '../../lib/jobs';

type Phase = 'idle' | 'queued' | 'running' | 'done' | 'failed' | 'cancelled' | 'missing';
const busyPhases: Phase[] = ['queued', 'running'];

export interface DialCreateDialogProps { endpoint: string; modelsDir?: string; onClose: () => void; onSaved?: (name: string) => void }

/** Live pair lines: non-empty, non-comment. Both columns pair by line index. */
const liveLines = (s: string) => s.split('\n').map(l => l.trim()).filter(l => l !== '' && !l.startsWith('#'));

/** The wire the maker node wants: "A ||| B" per line, negative side first. */
export function dialPairsWire(neg: string, pos: string): string {
  const a = liveLines(neg), b = liveLines(pos);
  return a.map((l, i) => `${l} ||| ${b[i] ?? ''}`).join('\n');
}

/** Non-live (comment/blank) line counts per column. The wire pairs by LIVE line order, not by row number,
 *  so unequal counts mean the two boxes' rows drift out of step - a warning line only, never a wire
 *  restructure (PRF2-D W4). Exported so the dialog and tests pin the same law. */
export function dialPairsCommentAsymmetry(neg: string, pos: string): boolean {
  const count = (s: string) => s.trim() === '' ? 0 : s.split('\n').filter(l => { const t = l.trim(); return t === '' || t.startsWith('#'); }).length;
  return count(neg) !== count(pos);
}

/** The owner minimal set: the maker node's user-facing inputs and nothing else. Pure so tests pin it. */
export function dialMakeGate(model: string, name: string, subjects: string, neg: string, pos: string): '' | 'needModel' | 'needName' | 'needSubjects' | 'needPairs' | 'needPairMatch' {
  if (!model.trim()) return 'needModel';
  const n = name.trim();
  if (n && (n.length > 80 || !/^[A-Za-z0-9_ -]+$/.test(n))) return 'needName';
  // The door law (engine d1f2cfd): `subjects` is REQUIRED non-blank at the door - a subjects-less dial
  // would spend the whole VRAM cycle and die at backend validation, so the dialog never starts one.
  if (!subjects.trim()) return 'needSubjects';
  const a = liveLines(neg), b = liveLines(pos);
  if (!a.length || !b.length) return 'needPairs';
  if (a.length !== b.length) return 'needPairMatch';
  return '';
}

/** Director-style *Create dial*: turn prompt pairs into a steering dial on the owned backend. */
export function DialCreateDialog({ endpoint, modelsDir, onClose, onSaved }: DialCreateDialogProps) {
  const { t } = useI18n();
  const [models, setModels] = useState<string[]>([]);
  const [model, setModel] = useState('');
  const [name, setName] = useState('');
  const [neg, setNeg] = useState('');
  const [pos, setPos] = useState('');
  const [subjects, setSubjects] = useState('');
  const [phase, setPhase] = useState<Phase>('idle');
  const [error, setError] = useState('');
  const [saved, setSaved] = useState<{ name: string; saved: boolean } | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const alive = useRef(true);
  // A <dialog> is invisible until opened: showModal on mount, close on unmount -
  // the same law DialRackDialog and DialPresetsDialog follow.
  useEffect(() => {
    const el = dialog.current;
    el?.showModal();
    return () => { if (el?.open) el.close(); };
  }, []);
  useEffect(() => () => { alive.current = false; }, []);
  useEffect(() => {
    readDialMakeModels(endpoint, modelsDir)
      .then(r => { if (alive.current) { setModels(r.models); setModel(m => m || r.models[0] || ''); } })
      .catch(e => { if (alive.current) setError(e instanceof Error ? e.message : String(e)); });
  }, [endpoint, modelsDir]);
  const gate = dialMakeGate(model, name, subjects, neg, pos);
  const pairDrift = dialPairsCommentAsymmetry(neg, pos);
  const busy = busyPhases.includes(phase);
  const locked = busy || phase === 'done';
  async function create() {
    // Belt over the disabled button: a gated create never starts, so a subjects-less dial can never
    // ride a cycle that the door would refuse anyway.
    if (dialMakeGate(model, name, subjects, neg, pos)) return;
    setError(''); setSaved(null); setPhase('queued');
    try {
      const { promptId } = await submitDialMake(endpoint, {
        model, pairs: dialPairsWire(neg, pos), subjects: subjects.trim(),
        ...(name.trim() ? { name: name.trim() } : {}),
      }, modelsDir);
      for (;;) {
        if (!alive.current) return;
        const s: DialMakeState = await dialMakeStatus(endpoint, promptId);
        if (!alive.current) return;
        if (s.state === 'done') { setPhase('done'); setSaved({ name: s.name ?? '', saved: !!s.saved }); onSaved?.(s.name ?? ''); return; }
        if (s.state === 'failed') { setError(s.error ?? 'Dial creation failed'); setPhase('failed'); return; }
        // The doc distinguishes the two terminal non-states: `cancelled` is a cancelled dial; `missing`
        // is an id the plane does not know as a queue row - each gets its own sentence (D16).
        if (s.state === 'cancelled') { setPhase('cancelled'); return; }
        if (s.state === 'missing') { setPhase('missing'); return; }
        setPhase(s.state);
        await new Promise(resolve => setTimeout(resolve, 1000));
      }
    } catch (e) { if (alive.current) { setError(e instanceof Error ? e.message : String(e)); setPhase('failed'); } }
  }
  return createPortal(
    <dialog ref={dialog} className="library-model-dialog dial-create-dialog" data-dial-create-dialog aria-label={t('studio.dials.create.title')}
      onCancel={e => { e.preventDefault(); onClose(); }}>
      <header><h2>{t('studio.dials.create.title')}</h2></header>
      <button type="button" className="action-button dial-create-close" onClick={onClose}>{t('studio.close')}</button>
      <div className="dial-create-top">
        <label><span>{t('studio.dials.create.name')}</span>
          <input type="text" data-dial-make-name maxLength={80} placeholder={t('studio.dials.create.nameAuto')} value={name} disabled={locked} onChange={e => setName(e.target.value)} /></label>
        <label><span>{t('studio.dials.create.model')}</span>
          <select data-dial-make-model value={model} disabled={locked} onChange={e => setModel(e.target.value)}>
            <option value="">{t('studio.dials.create.model')}</option>
            {models.map(m => <option key={m} value={m}>{m}</option>)}
          </select></label>
      </div>
      <label><span>{t('studio.dials.create.subjects')}</span>
        <textarea data-dial-make-subjects rows={3} maxLength={2000} value={subjects} disabled={locked}
          onChange={e => setSubjects(e.target.value)} placeholder={'A young woman\nAn old man\nA golden dog\nA horse'} />
        <span className="media-help">{t('studio.dials.create.subjectsHelp')}</span></label>
      <p className="media-help">{t('studio.dials.create.hint')}</p>
      {/* The direction law (doc §5.1b): the wire is `A ||| B` with A the NEGATIVE pole, and the dialog
          shows the wire's own order - negative column LEFT, positive RIGHT - so the boxes, the hint and
          the composed wire all agree. */}
      <div className="dial-create-cols">
        <label><span>{t('studio.dials.create.negLabel')}</span>
          <textarea data-dial-make-neg rows={5} maxLength={2000} value={neg} disabled={locked}
            onChange={e => setNeg(e.target.value)} placeholder={'{subject} stands perfectly still.'} />
          <span className="media-help">{t('studio.dials.create.negHelp')}</span></label>
        <label><span>{t('studio.dials.create.posLabel')}</span>
          <textarea data-dial-make-pos rows={5} maxLength={2000} value={pos} disabled={locked}
            onChange={e => setPos(e.target.value)} placeholder={'{subject} runs quickly across the scene.'} />
          <span className="media-help">{t('studio.dials.create.posHelp')}</span></label>
      </div>
      {pairDrift && !locked && <p className="media-help" role="status" data-dial-pair-drift>{t('studio.dials.create.pairDrift')}</p>}
      <div className="wb-ref-toolbar">
        <button type="button" className="wb-dock-action" data-dial-make-run disabled={locked || !!gate} title={gate ? t(`studio.dials.create.${gate}`) : undefined} onClick={() => void create()}>{t('studio.dials.create.run')}</button>
      </div>
      {gate && !locked && <p className="media-help" role="status">{t(`studio.dials.create.${gate}`)}</p>}
      <p role="status" data-dial-make-status>{phase === 'queued' ? t('studio.dials.create.queued') : phase === 'running' ? t('studio.dials.create.running') : phase === 'cancelled' ? t('studio.dials.create.cancelled') : phase === 'missing' ? t('studio.dials.create.missing') : saved ? (saved.saved ? t('studio.dials.create.saved', { name: saved.name }) : t('studio.dials.create.unsaved')) : ''}</p>
      {error && <p className="error-message" role="alert">{error}</p>}
    </dialog>, document.documentElement);
}
