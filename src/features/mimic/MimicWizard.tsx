import { useEffect, useRef, useState } from 'react';
import { convertFileSrc, isTauri } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { useI18n } from '../../i18n/I18nProvider';
import { clipFrame, openClip, pickMedia } from '../../lib/analysis';
import { dropCssPoint } from '../../lib/media';
import { cancelRefMod, keepRefModFile, readRefMods, refModDecodeStatus, refModStatus } from '../../lib/jobs';
import { mimicTitle } from '../../lib/h3Prompt';
import { showPartsEvent } from '../../lib/setup';
import { checkMimic, makeFigures, mimicError, mimicHandoff, mimicModels, mimicPart, mimicPartFrom, mimicTokens, mimicVideoModels, modelsFor, saveMimic, markSelection, showMarks, usedMarks, validMimicName, MIMIC_MAX, MIMIC_MIN, type MimicCheck, type MimicDetail, type MimicMark, type MimicSize, type MimicStyle } from '../../lib/mimic';
import type { WizardHandoff, WizardModel } from '../../lib/wizards';
import { MoviePlayer } from '../wizards/MoviePlayer';
import { TrimStrip } from '../studio/TrimStrip';
import { BeginnerModelDownload } from '../beginner/BeginnerModelDownload';
import { MimicDescribe } from './MimicDescribe';
import { MimicMarks } from './MimicMarks';
import './mimic.css';

const VIDEO = /\.(mp4|mov|webm|mkv|m4v)$/i;
const stem = (path: string) => (path.split(/[\\/]/).pop() ?? '').replace(/\.[^.]+$/, '').replace(/[^\p{L}\p{N} \-_()]+/gu, ' ').replace(/\s+/g, ' ').trim().slice(0, 60);
interface Source { path: string; name: string; duration: number; width: number; height: number; fps: number; count: number }
interface Figures { promptId: string; index: number; path: string; seconds: number; people: number; style: MimicStyle }
type Job = { what: 'figures' | 'save'; state: 'sending' | 'queued' | 'running'; promptId?: string };
/** One figures or save job from the click to its end. `stop`: Stop was pressed; `left`: another video took its place, nobody waits for it. */
interface Run { what: Job['what']; promptId?: string; stop?: boolean; left?: boolean }
/** Status questions in a row that may fail before a job counts as lost: a busy backend answers late. */
const MISSES = 5;
const pause = (ms: number) => new Promise(done => setTimeout(done, ms));

export interface MimicWizardProps {
  active: boolean;
  endpoint?: string;
  roots?: { models?: string };
  /** Environment root, for downloads when no models folder is set. */
  root?: string;
  models: WizardModel[] | null;
  onPrepare: (draft: Omit<WizardHandoff, 'n'>) => void;
  onOpenGenerate?: () => void;
  /** Shown on the wizard's entry while it works. */
  onWorking?: (text: string) => void;
  /** Why Generate cannot take a draft right now. */
  busyReason?: string;
}

/** Mimic: a video in, a movement out. Grey figures are made and shown first; only then is the file written. */
export function MimicWizard({ active, endpoint, roots, root, models, onPrepare, onOpenGenerate, onWorking, busyReason = '' }: MimicWizardProps) {
  const { t } = useI18n();
  const native = isTauri(), backend = endpoint?.trim() ?? '';
  const [source, setSource] = useState<Source | null>(null);
  const [part, setPart] = useState({ start: 0, seconds: 5 });
  const [count, setPeople] = useState(1);
  // Marked people and objects replace the plain number; they belong to the first frame of the part.
  const [marking, setMarking] = useState(false), [marks, setMarks] = useState<MimicMark[]>([]), [frame, setFrame] = useState<{ key: string; src: string; path: string } | null>(null);
  const [understood, setUnderstood] = useState<{ of: string; path?: string; src?: string; error?: string } | null>(null);
  const [style, setStyle] = useState<MimicStyle>('all');
  // Everything but the background: nobody is counted or named, marks only correct what stays.
  const all = style === 'all', used = usedMarks(marks), people = all ? 1 : used.length || count;
  const choose = (next: MimicStyle) => change(() => { if ((next === 'all') !== all) setMarks([]); setStyle(next); });
  const [detail, setDetail] = useState<MimicDetail>('fine');
  const [figures, setFigures] = useState<Figures | null>(null);
  const [name, setName] = useState(''), [movement, setMovement] = useState(''), [size, setSize] = useState<MimicSize>('Full');
  const [saved, setSaved] = useState<{ name: string; seconds: number } | null>(null);
  const [job, setJob] = useState<Job | null>(null);
  const [check, setCheck] = useState<MimicCheck | null>(null), [checking, setChecking] = useState(false);
  /** The message is about FFmpeg, which Backend can install. */
  const [needs, setNeeds] = useState(false);
  const [error, setError] = useState(''), [over, setOver] = useState(false), [cancelled, setCancelled] = useState(false);
  const zone = useRef<HTMLDivElement>(null), alive = useRef(true), asked = useRef(0);
  const run = useRef<Run | null>(null), drop = useRef<(mine: Run) => void>(() => {});
  // Ends a job on the backend that nobody waits for; the next one would queue behind it.
  drop.current = mine => { if (mine.promptId) void cancelRefMod(backend, mine.promptId).catch(() => {}); };
  useEffect(() => { alive.current = true; return () => { alive.current = false; const mine = run.current; if (mine?.what === 'figures') { mine.left = true; drop.current(mine); } }; }, []);
  const show = (e: unknown) => { const { key, text, n } = mimicError(e); setError(key ? t(key, n ? { n } : undefined) : text); setNeeds(key === 'mimic.error.ffmpeg'); };

  const look = async () => {
    if (!native || !backend) { setCheck(null); return; }
    setChecking(true);
    try { const c = await checkMimic(backend); if (alive.current) setCheck(c); }
    catch (e) { if (alive.current) { setCheck(null); show(e); } }
    finally { if (alive.current) setChecking(false); }
  };
  useEffect(() => { if (active) void look(); }, [active, backend]); // eslint-disable-line react-hooks/exhaustive-deps
  const working = job ? t(job.what === 'figures' ? 'mimic.figures.working' : 'mimic.save.working') : '';
  useEffect(() => { onWorking?.(working); }, [working, onWorking]);

  // Another part, count or style needs other figures; what is shown is always what would be saved.
  const change = (apply: () => void) => { apply(); setFigures(null); setSaved(null); setError(''); setCancelled(false); };
  const open = async (path: string) => {
    // A file that is being written must not be lost; figures of a video nobody wants any more may.
    const saving = () => { const busy = run.current?.what === 'save'; if (busy) setError(t('mimic.source.saving')); return busy; };
    if (saving()) return;
    if (!VIDEO.test(path)) { setError(t('mimic.source.videoOnly')); return; }
    const mine = ++asked.current;
    try {
      const clip = await openClip(path);
      if (!alive.current || mine !== asked.current || saving()) return;
      if (run.current) { run.current.left = true; drop.current(run.current); run.current = null; setJob(null); }
      change(() => { setSource({ path, name: clip.name, duration: clip.duration, width: clip.width, height: clip.height, fps: clip.fps, count: clip.count }); setMarks([]); setMovement(''); setPart(mimicPart(clip.duration, 0, 5)); setName(stem(path)); });
    } catch (e) { if (alive.current && mine === asked.current) show(e); }
  };
  // A new name changes nothing in the figures; other dots do.
  const mark = (next: MimicMark[]) => { if (JSON.stringify(markSelection(next)) === JSON.stringify(markSelection(marks))) { setMarks(next); setSaved(null); } else change(() => setMarks(next)); };
  const live = useRef(open); live.current = open;
  // Native webviews deliver files from outside as paths for the whole window; the zone under the pointer takes them.
  useEffect(() => {
    if (!native || !active) return;
    let on = true, stop: (() => void) | undefined;
    const hit = (p: { x: number; y: number }) => { const { x, y } = dropCssPoint(p), r = zone.current?.getBoundingClientRect(); return !!r && r.width > 0 && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom; };
    try {
      void getCurrentWebview().onDragDropEvent(e => {
        if (e.payload.type === 'leave') { setOver(false); return; }
        const inside = hit(e.payload.position); setOver(e.payload.type !== 'drop' && inside);
        if (e.payload.type === 'drop' && inside && on && e.payload.paths[0]) void live.current(e.payload.paths[0]);
      }).then(s => { if (on) stop = s; else s(); }, () => {});
    } catch { /* partial runtime: Choose still works */ }
    return () => { on = false; stop?.(); };
  }, [native, active]);

  // Another start shows another picture: boxes drawn on the old one would lie beside the people.
  const setStart = (start: number) => change(() => { if (start !== part.start) setMarks([]); setPart(p => ({ ...p, start })); });
  const frameIndex = source ? Math.max(0, Math.min(source.count - 1, Math.round(part.start * source.fps) || 0)) : 0, frameKey = source ? `${source.path}#${frameIndex}` : '';
  useEffect(() => {
    if (!marking || !source || frame?.key === frameKey) return;
    const wait = setTimeout(() => void clipFrame(source.path, frameIndex, source.count).then(p => { if (alive.current) setFrame({ key: frameKey, src: convertFileSrc(p), path: p }); }, show), 250);
    return () => clearTimeout(wait);
  }, [marking, frameKey, frame?.key]); // eslint-disable-line react-hooks/exhaustive-deps

  /** Follows one prompt until it ends; `poll` answers its state. Null when nobody waits for it any more. */
  const follow = async <T extends { state: string }>(mine: Run, promptId: string, poll: () => Promise<T>): Promise<T | null> => {
    mine.promptId = promptId;
    const gone = () => !alive.current || !!mine.left;
    if (gone() || mine.stop) drop.current(mine);
    for (let misses = 0; ;) {
      if (gone()) return null;
      let s: T;
      try { s = await poll(); misses = 0; } catch (e) { if (++misses >= MISSES) throw e; await pause(1000); continue; }
      if (gone()) return null;
      if (s.state === 'queued' || s.state === 'running') { setJob({ what: mine.what, state: s.state, promptId }); await pause(1000); continue; }
      mine.promptId = undefined;
      return s;
    }
  };
  const start = async (what: Job['what'], work: (mine: Run) => Promise<void>) => {
    if (job || !backend) return;
    const mine: Run = { what }; run.current = mine;
    setError(''); setCancelled(false); setJob({ what, state: 'sending' });
    try { await work(mine); } catch (e) { drop.current(mine); if (alive.current && !mine.left) { if (mine.stop && !mine.promptId) setCancelled(true); else show(e); } }
    finally { if (run.current === mine) { run.current = null; if (alive.current) setJob(null); } }
  };
  const ended = (s: { state: string; error?: string } | null) => { if (!s) return; if (s.state === 'failed') show(s.error ?? ''); else setCancelled(true); };
  const draw = () => start('figures', async mine => {
    if (!source) return;
    // The figures already shown stay until the new ones are done: a failed or stopped redraw must not throw the unsaved one away.
    const { promptId, seconds } = await makeFigures(backend, { path: source.path, ...part, people, style, marks: markSelection(marks), detail });
    const s = await follow(mine, promptId, () => refModDecodeStatus(backend, promptId));
    if (s?.state === 'done') { const index = s.files.findIndex(f => f.media === 'video'), file = s.files[index]; if (file) { setFigures({ promptId, index, path: file.path, seconds, people, style }); setSaved(null); } else show('MIMIC_GONE'); }
    else ended(s);
  });
  const save = () => start('save', async mine => {
    if (!figures) return;
    // The marks cannot change while the figures are shown, only their names.
    const who = all ? [] : used.map(m => m.name.trim());
    const { promptId } = await saveMimic(backend, { figures: figures.promptId, name: name.trim(), movement: movement.trim(), size, people: figures.people, style: figures.style, ...(who.some(Boolean) ? { who } : {}) }, roots?.models);
    const s = await follow(mine, promptId, () => refModStatus(backend, promptId));
    if (s?.state === 'done') setSaved({ name: s.result.name, seconds: figures.seconds }); else ended(s);
  });
  // While the part is still cut and sent there is nothing to cancel yet; it is as soon as it has a number.
  const stop = () => { const mine = run.current; if (!mine) return; mine.stop = true; setJob(j => j && { ...j }); if (mine.promptId) void cancelRefMod(backend, mine.promptId).catch(show); };
  const nameOk = validMimicName(name.trim());
  // The grey clip as an ordinary video, independent of the Mimic file; the preview itself is temporary.
  const [kept, setKept] = useState<{ of: string; path: string } | null>(null);
  const keep = async () => {
    if (!figures) return;
    setError('');
    try { const path = await keepRefModFile(figures.promptId, figures.index, `${nameOk ? name.trim() : 'mimic'}_${figures.style}_figures`); if (alive.current) setKept({ of: figures.promptId, path }); } catch (e) { if (alive.current) show(e); }
  };
  const videoModel = models ? mimicVideoModels(models)[0] : undefined;
  const use = async () => {
    if (!saved || !videoModel) return;
    try {
      // The instruction as the file holds it, so the prompt and the file say the same.
      const entry = (await readRefMods(backend)).find(e => e.name === saved.name);
      onPrepare(mimicHandoff(saved.name, entry?.description ?? movement.trim(), saved.seconds, videoModel, source ?? undefined)); onOpenGenerate?.();
    } catch (e) { show(e); }
  };

  const packMissing = !!check?.nodes.some(n => n.startsWith('DaSiWa')), coreMissing = !!check?.nodes.some(n => !n.startsWith('DaSiWa'));
  const missing = check && !check.nodes.length ? modelsFor(style, !!used.length).filter(m => !check.models[m]) : [];
  const blocked = !native ? t('mimic.native') : !backend ? t('mimic.backend') : !check ? t(checking ? 'mimic.checking' : 'mimic.backend') : check.nodes.length ? t(packMissing ? 'mimic.packMissing' : 'mimic.coreMissing') : missing.length ? t('mimic.modelMissing', { names: missing.map(m => mimicModels[m].name).join(', ') }) : '';
  // What the dots select is shown on the picture as soon as they rest; only the newest question counts.
  const selection = frame?.key === frameKey && (all || used.length) ? JSON.stringify([frame.path, markSelection(marks), all ? 'all' : 'clay']) : '';
  const [behind, setBehind] = useState(false);
  useEffect(() => {
    setBehind(false);
    if (!selection || blocked || job || understood?.of === selection) return;
    let on = true, prompt = '', misses = 0;
    const wait = setTimeout(() => void (async () => {
      const [path, dots, how] = JSON.parse(selection);
      try {
        prompt = (await showMarks(backend, path, dots, how)).promptId;
        if (!on) { void cancelRefMod(backend, prompt).catch(() => {}); return; }
        for (;;) {
          let s: Awaited<ReturnType<typeof refModDecodeStatus>>;
          try { s = await refModDecodeStatus(backend, prompt); misses = 0; } catch (e) { if (!on) return; if (++misses >= MISSES) throw e; await pause(1000); if (!on) return; continue; }
          if (!on) return;
          if (s.state === 'queued' || s.state === 'running') { setBehind(s.state === 'queued'); await pause(250); if (!on) return; continue; }
          prompt = '';
          if (s.state === 'done' && s.files[0]) setUnderstood({ of: selection, path: s.files[0].path, src: convertFileSrc(s.files[0].path) });
          else { const { key, text, n } = mimicError(s.state === 'failed' ? s.error : ''); setUnderstood({ of: selection, error: key ? t(key, n ? { n } : undefined) : text || t('mimic.cancelled') }); }
          return;
        }
      } catch (e) { if (on) { const { key, text } = mimicError(e); setUnderstood({ of: selection, error: key ? t(key) : text }); } }
    })(), 500);
    return () => { on = false; clearTimeout(wait); if (prompt) void cancelRefMod(backend, prompt).catch(() => {}); };
  }, [selection, blocked, !!job]); // eslint-disable-line react-hooks/exhaustive-deps
  const step = (n: number, title: string) => <h4 className="mimic-step-title"><span aria-hidden="true">{n}</span>{title}</h4>;
  return <div className="forge-card wizards-form mimic" data-mimic>
    <div className="forge-card-head"><h3 className="forge-card-title">{t('mimic.name')}</h3></div>
    <p className="forge-note">{t('mimic.intro')}</p>
    {blocked && <div className="wizards-missing" data-mimic-blocked>
      <p className="forge-note" role="status">{blocked}{coreMissing && packMissing ? ` ${t('mimic.coreMissing')}` : ''}</p>
      {native && backend && <button type="button" className="forge-ghost" data-mimic-check disabled={checking} onClick={() => void look()}>{t('mimic.checkAgain')}</button>}
      {missing.map(m => <details key={m} data-mimic-model={m} open>
        <summary>{t('mimic.modelDownload', { name: mimicModels[m].name, license: mimicModels[m].license })}</summary>
        <BeginnerModelDownload guide={{ name: mimicModels[m].name, repo: mimicModels[m].repo, files: [check!.files[m]], target: mimicModels[m].target }} root={root} modelsDir={roots?.models} onStatus={s => { if (s.state === 'succeeded') void look(); }}/>
      </details>)}
      {!!missing.length && <p className="forge-note">{t('mimic.modelRestart')}</p>}
    </div>}
    <section className="wizards-step" data-mimic-step="source">
      {step(1, t('mimic.step.source'))}
      <div ref={zone} className={`wizards-drop mimic-drop${over ? ' over' : ''}${source ? ' filled' : ''}`} data-mimic-drop>
        {source ? <MoviePlayer path={source.path} media="video" toSrc={convertFileSrc} label={source.name}/> : <div className="forge-empty"><strong>{t('mimic.source.empty')}</strong><span>{t('mimic.source.body')}</span></div>}
      </div>
      <div className="wizards-row"><button type="button" className="forge-ghost" data-mimic-choose disabled={!native || job?.what === 'save'} onClick={() => void pickMedia(t('mimic.source.choose')).then(p => { if (p) void open(p); }, show)}>{t('mimic.source.choose')}</button>
        {source && <span className="forge-note">{`${source.width} × ${source.height} · ${source.duration.toFixed(1)} s`}</span>}</div>
      {source && <>
        <div className="mimic-fields">
          <label className="forge-field"><span>{t('mimic.part.start')}</span><input type="number" data-mimic-start min={0} max={Math.max(0, source.duration - MIMIC_MIN)} step={0.1} value={part.start} disabled={!!job} onChange={e => setStart(Number(e.target.value))} onBlur={() => setPart(p => mimicPartFrom(source.duration, p.start, p.seconds))}/></label>
          <label className="forge-field"><span>{t('mimic.part.seconds')}</span><input type="number" data-mimic-seconds min={MIMIC_MIN} max={Math.min(MIMIC_MAX, source.duration)} step={0.1} value={part.seconds} disabled={!!job} onChange={e => change(() => setPart(p => ({ ...p, seconds: Number(e.target.value) })))} onBlur={() => setPart(p => mimicPart(source.duration, p.start, p.seconds))}/></label>
        </div>
        {!job && <TrimStrip path={source.path} name={source.name} duration={source.duration} start={part.start} end={part.start + part.seconds} onChange={p => setStart(mimicPart(source.duration, p.trimStart, part.seconds).start)}/>}
        <p className="forge-note">{t('mimic.part.hint')}</p>
      </>}
    </section>
    <section className="wizards-step" data-mimic-step="people">
      {step(2, t('mimic.step.people'))}
      <div className="wizards-methods" role="group" aria-label={t('mimic.style')}>
        {(['all', 'clay', 'body'] as const).map(s => <button type="button" key={s} className="forge-ghost" data-mimic-style={s} aria-pressed={style === s} disabled={!!job} onClick={() => choose(s)}>{t(`mimic.style.${s}`)}</button>)}
      </div>
      <p className="forge-note" data-mimic-style-hint>{t(`mimic.style.${style}.hint`)}</p>
      {!all && <div className="mimic-fields"><label className="forge-field"><span>{t('mimic.people')}</span><select data-mimic-people value={people} disabled={!!job || !!used.length} onChange={e => change(() => setPeople(Number(e.target.value)))}>{Array.from({ length: 8 }, (_, i) => <option key={i} value={i + 1}>{i + 1}</option>)}</select></label></div>}
      {source && <div className="wizards-step">
        <div className="wizards-row"><button type="button" className="forge-ghost" data-mimic-mark aria-expanded={marking} disabled={!!job} onClick={() => setMarking(m => !m)}>{t(all ? 'mimic.all.title' : 'mimic.mark.title')}</button>
          <span className="forge-note">{used.length ? t('mimic.mark.count', { count: String(used.length) }) : t(all ? 'mimic.all.why' : 'mimic.mark.why')}</span>
          {!!marks.length && <button type="button" className="forge-ghost" data-mimic-mark-clear disabled={!!job} onClick={() => change(() => setMarks([]))}>{t('mimic.mark.clear')}</button>}</div>
        {marking && (frame?.key === frameKey ? <>
          <MimicMarks key={frame.src} src={frame.src} preview={understood?.of === selection ? understood.src : undefined} marks={marks} style={style} disabled={!!job} onChange={mark}/>
          {!!selection && <p className={understood?.of === selection && understood.error ? 'error-message' : 'forge-note'} role="status" data-mimic-understood>{understood?.of !== selection ? t(blocked ? 'mimic.mark.later' : behind ? 'mimic.state.queued' : 'mimic.mark.looking') : understood.error || t(all ? 'mimic.all.check' : 'mimic.mark.check')}</p>}
        </> : <p className="forge-note" role="status">{t('mimic.mark.loading')}</p>)}
      </div>}
      {style !== 'body' && <div className="mimic-fields"><label className="forge-field"><span>{t('mimic.detail')}</span><select data-mimic-detail value={detail} disabled={!!job} onChange={e => change(() => setDetail(e.target.value as MimicDetail))}>{(['fine', 'smooth'] as const).map(d => <option key={d} value={d}>{t(`mimic.detail.${d}`)}</option>)}</select></label></div>}
      <div className="wizards-row">
        <button type="button" className="action-button" data-mimic-draw disabled={!!blocked || !source || !!job} title={blocked || undefined} onClick={() => void draw()}>{t(figures ? 'mimic.figures.again' : 'mimic.figures.make')}</button>
        {job?.what === 'figures' && <button type="button" className="forge-ghost" data-mimic-stop disabled={!!run.current?.stop} onClick={stop}>{t('mimic.stop')}</button>}
      </div>
    </section>
    {figures && <section className="wizards-step" data-mimic-step="save">
      {step(3, t('mimic.step.save'))}
      <MoviePlayer path={figures.path} media="video" toSrc={convertFileSrc} label={t('mimic.figures.label')} data-mimic-figures/>
      <p className="forge-note">{t(all ? 'mimic.all.figures' : 'mimic.figures.check')}</p>
      <div className="wizards-row"><button type="button" className="forge-ghost" data-mimic-keep disabled={!!job || kept?.of === figures.promptId} onClick={() => void keep()}>{t('mimic.keep')}</button>
        <span className="forge-note" role="status" data-mimic-kept>{kept?.of === figures.promptId ? t('mimic.kept', { name: kept.path.split(/[\\/]/).slice(-3).join('/') }) : t('mimic.keepHint')}</span></div>
      <div className="mimic-fields">
        <label className="forge-field"><span>{t('mimic.save.name')}</span><input type="text" data-mimic-name maxLength={100} value={name} disabled={!!job} aria-invalid={!nameOk} onChange={e => { setName(e.target.value); setSaved(null); }}/></label>
        <label className="forge-field"><span>{t('mimic.save.size')}</span><select data-mimic-size value={size} disabled={!!job} onChange={e => { setSize(e.target.value as MimicSize); setSaved(null); }}>{(['Full', 'Light'] as const).map(s => <option key={s} value={s}>{t(`mimic.size.${s.toLowerCase()}`, { tokens: String(mimicTokens[s]) })}</option>)}</select></label>
      </div>
      <label className="forge-field"><span>{t('mimic.save.movement')}</span><textarea data-mimic-movement rows={2} maxLength={600} placeholder={t('mimic.save.movementPlaceholder')} value={movement} disabled={!!job} onChange={e => { setMovement(e.target.value); setSaved(null); }}/></label>
      {source && <MimicDescribe key={`${figures.promptId}`} root={root} path={source.path} {...part} names={all ? [] : used.map(m => m.name.trim())} painted={!all && used.length && understood?.of === selection ? understood.path : undefined} waiting={!all && !!used.length && !(understood?.of === selection && understood.path)}
        text={movement} max={600} disabled={!!job} onText={s => { setMovement(s); setSaved(null); }} onNames={names => { const ids = used.map(m => m.id); mark(marks.map(m => { const i = ids.indexOf(m.id); return i < 0 || m.name.trim() ? m : { ...m, name: names[i] ?? '' }; })); }}/>}
      {!nameOk && <p className="forge-note" role="status">{t('mimic.error.name')}</p>}
      <div className="wizards-row">
        <button type="button" className="action-button" data-mimic-save disabled={!!blocked || !nameOk || !!job || !!saved} title={blocked || undefined} onClick={() => void save()}>{t('mimic.save.run')}</button>
        {job?.what === 'save' && <button type="button" className="forge-ghost" data-mimic-stop disabled={!!run.current?.stop} onClick={stop}>{t('mimic.stop')}</button>}
      </div>
    </section>}
    {job && <p role="status" data-mimic-status={job.state}>{working} {t(`mimic.state.${job.state}`)}</p>}
    {cancelled && !job && <p role="status" data-mimic-status="cancelled">{t('mimic.cancelled')}</p>}
    {saved && <section className="wizards-step" data-mimic-saved>
      <p role="status">{t('mimic.saved', { name: mimicTitle(saved.name) })}</p>
      <div className="wizards-row"><button type="button" className="action-button" data-mimic-use disabled={!videoModel || !!busyReason} title={busyReason || (videoModel ? undefined : t('mimic.noVideoModel'))} onClick={() => void use()}>{t('mimic.use')}</button>
        <span className="forge-note">{busyReason || t(videoModel ? 'mimic.useHint' : 'mimic.noVideoModel')}</span></div>
    </section>}
    {error && <p className="error-message" role="alert" data-mimic-error>{error}{needs && <> <button type="button" className="forge-ghost" data-mimic-ffmpeg onClick={() => window.dispatchEvent(new CustomEvent(showPartsEvent, { detail: 'ffmpeg' }))}>{t('mimic.error.ffmpegOpen')}</button></>}</p>}
  </div>;
}
