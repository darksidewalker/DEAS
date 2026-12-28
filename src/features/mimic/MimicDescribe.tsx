import { useEffect, useRef, useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { cancelDescribe } from '../../lib/analysis';
import { discoverLlmModels, requestLlmSetup, type LlmModel } from '../../lib/llm';
import { describeMovement, mimicError, type MimicMovement } from '../../lib/mimic';
import { usePref } from '../../lib/preferences';
import { PictureHost } from '../forge/ForgeButton';

const isString = (v: unknown): v is string => typeof v === 'string';
const keyOf = (m: LlmModel) => `${m.provider}:${m.id}`;

export interface MimicDescribeProps {
  root?: string;
  path: string;
  start: number;
  seconds: number;
  /** Names of the marks in order (empty = the model finds one), and the picture that shows them in colour. */
  names: string[];
  painted?: string;
  /** Marks without their picture yet. */
  waiting: boolean;
  text: string;
  max: number;
  disabled: boolean;
  onText: (text: string) => void;
  onNames: (names: string[]) => void;
}

/** The LLM set up under Backend → LLM looks at the part: who or what moves, which parts of it, and how. The text stays the user's. */
export function MimicDescribe({ root, path, start, seconds, names, painted, waiting, text, max, disabled, onText, onNames }: MimicDescribeProps) {
  const { t } = useI18n();
  const [models, setModels] = useState<LlmModel[] | null>(null), [rev, setRev] = useState(0);
  const [picked, setPicked] = usePref('mimic.describeModel', '', isString);
  const [running, setRunning] = useState(''), [error, setError] = useState('');
  const [found, setFound] = useState<MimicMovement | null>(null), [before, setBefore] = useState<string | null>(null);
  const live = useRef('');
  useEffect(() => () => { if (live.current) void cancelDescribe(live.current).catch(() => {}); live.current = ''; }, []);
  useEffect(() => { const bump = () => setRev(n => n + 1); window.addEventListener('deas:llm-changed', bump); return () => window.removeEventListener('deas:llm-changed', bump); }, []);
  useEffect(() => {
    if (!root) { setModels([]); return; }
    let on = true;
    // A server stays the default over a local GGUF: that one needs its image reader beside it and memory on this machine.
    discoverLlmModels(root).then(l => { if (on) setModels([...l.models].sort((a, b) => Number(a.provider === 'local') - Number(b.provider === 'local'))); }, () => { if (on) setModels([]); });
    return () => { on = false; };
  }, [root, rev]);
  const model = models?.find(m => keyOf(m) === picked) ?? models?.[0];
  const run = async () => {
    if (!root || !model || running) return;
    const id = crypto.randomUUID();
    live.current = id; setRunning(id); setError(''); setFound(null);
    try {
      const out = await describeMovement({ root, model: model.provider === 'local' ? `local:${model.id}` : model.id, path, start, seconds, names, painted, requestId: id });
      if (live.current !== id) return;
      setFound(out); setBefore(text); onText(out.summary.slice(0, max));
      if (names.some(n => !n)) onNames(out.movers.map(m => m.name));
    } catch (e) {
      if (live.current !== id) return;
      const { key, text: raw } = mimicError(e);
      if (!raw.startsWith('MIMIC_STOPPED')) setError(key ? t(key) : raw);
    } finally { if (live.current === id) { live.current = ''; setRunning(''); } }
  };
  const add = (sentence: string) => { setBefore(text); onText(`${text.trim()} ${sentence}`.trim().slice(0, max)); };
  if (models && !models.length) return <div className="wizards-row" data-mimic-describe-setup><button type="button" className="forge-ghost" disabled={!root} onClick={() => requestLlmSetup()}>{t('mimic.describe.setup')}</button><span className="forge-note">{t('mimic.describe.none')}</span></div>;
  return <div className="mimic-describe" data-mimic-describe>
    <div className="wizards-row">
      <button type="button" className="forge-ghost" data-mimic-describe-run disabled={disabled || !model || !!running || waiting} title={waiting ? t('mimic.mark.looking') : undefined} onClick={() => void run()}>{t(running ? 'mimic.describe.running' : 'mimic.describe.run')}</button>
      {running && <button type="button" className="forge-ghost" data-mimic-describe-stop onClick={() => void cancelDescribe(running).catch(() => {})}>{t('mimic.stop')}</button>}
      {before !== null && !running && <button type="button" className="forge-ghost" data-mimic-describe-undo disabled={disabled} onClick={() => { onText(before); setBefore(null); }}>{t('mimic.describe.undo')}</button>}
      <select data-mimic-describe-model aria-label={t('mimic.describe.model')} title={t('mimic.describe.model')} value={model ? keyOf(model) : ''} disabled={disabled || !!running || !models} onChange={e => setPicked(e.target.value)}>{(models ?? []).map(m => <option key={keyOf(m)} value={keyOf(m)}>{m.name}</option>)}</select>
    </div>
    <p className="forge-note">{t('mimic.describe.hint')}</p>
    {model && <PictureHost root={root} model={keyOf(model)}/>}
    {error && <p className="error-message" role="alert" data-mimic-describe-error>{error}</p>}
    {found && <div role="status" data-mimic-describe-found>
      <p className="forge-note">{t('mimic.describe.check')}</p>
      {found.movers.map((m, i) => <div className="mimic-mover" key={i} data-mimic-mover={i + 1}>
        <strong>{m.name}</strong><span className="mimic-mover-parts">{m.parts.join(', ')}</span>
        <p>{m.movement}</p>
        {m.movement && <button type="button" className="forge-ghost" data-mimic-mover-add={i + 1} aria-label={`${t('mimic.describe.add')}: ${m.name}`} disabled={disabled || text.includes(m.movement)} onClick={() => add(`${m.name[0].toUpperCase()}${m.name.slice(1)}: ${m.movement}`)}>{t('mimic.describe.add')}</button>}
      </div>)}
    </div>}
  </div>;
}
