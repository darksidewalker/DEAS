import { revealLabel } from '../../lib/host';
import { useEffect, useRef, useState } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { NumberField } from '../../components/NumberField';
import type { MediaItem } from '../../lib/media';
import { rateOf } from '../../lib/frameStep';
import { isBoolean, oneOf, usePref } from '../../lib/preferences';
import { inspectFinishClips, type FinishClipInfo } from '../../lib/tveFinish';
import {
  ASSEMBLY_MAX, ASSEMBLY_MIN, assemblyEdges, assemblyFits, assemblyLayouts, assemblyQualities, assemblyShapes, assemblyStatus, cancelAssembly, labelPositions, localVideos, openVideoTool,
  pickVideos, planAssembly, previewAssembly, shortRate, shortTime, startAssembly, videoItem, videoToolError,
  type AssemblyFit, type AssemblyLayout, type AssemblyQuality, type AssemblyRequest, type AssemblyShape, type AssemblyStatus, type AssemblyVerdict, type LabelPosition,
} from '../../lib/videoTools';
import { VideoToolWindow } from './VideoToolWindow';

interface Row { id: number; item: MediaItem; label: string; info: FinishClipInfo | null; error: string }
const whole = (min: number, max: number) => (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && v >= min && v <= max;

/**
 * Several local videos beside each other in one file (PLAN R-02): order, labels, layout, fit, sound and an AV1 export with
 * progress and Stop. Everything runs in FFmpeg on this PC; sources are only read and no file is ever replaced.
 */
export function VideoAssembly({ items, onClose }: { items: MediaItem[]; onClose: () => void }) {
  const { t } = useI18n();
  const native = isTauri();
  const say = (e: unknown) => videoToolError(e, t);
  const count = useRef(0);
  const [rows, setRows] = useState<Row[]>([]);
  const [layout, setLayout] = usePref<AssemblyLayout>('video.assembly.layout', 'row', oneOf(...assemblyLayouts));
  const [columns, setColumns] = usePref<number>('video.assembly.columns', 2, whole(1, ASSEMBLY_MAX));
  const [fit, setFit] = usePref<AssemblyFit>('video.assembly.fit', 'contain', oneOf(...assemblyFits));
  const [shape, setShape] = usePref<AssemblyShape>('video.assembly.shape', 'auto', oneOf(...assemblyShapes));
  const [maxEdge, setMaxEdge] = usePref<number>('video.assembly.maxEdge', 3840, (v): v is number => assemblyEdges.some(e => e === v));
  const [length, setLength] = usePref<'longest' | 'shortest'>('video.assembly.length', 'longest', oneOf('longest', 'shortest'));
  const [labels, setLabels] = usePref<boolean>('video.assembly.labels', false, isBoolean);
  const [position, setPosition] = usePref<LabelPosition>('video.assembly.labelPosition', 'top-left', oneOf(...labelPositions));
  const [size, setSize] = usePref<number>('video.assembly.labelSize', 6, whole(2, 20));
  const [quality, setQuality] = usePref<AssemblyQuality>('video.assembly.quality', 'balanced', oneOf(...assemblyQualities));
  const [encoder, setEncoder] = usePref<'auto' | 'cpu'>('video.assembly.encoder', 'auto', oneOf('auto', 'cpu'));
  // 'first' follows the first clip that has sound until something is chosen; a clip is remembered by its row.
  const [sound, setSound] = useState<'first' | 'none' | 'mix' | number>('first');
  const [verdict, setVerdict] = useState<AssemblyVerdict | null>(null);
  const [error, setError] = useState('');
  const [still, setStill] = useState('');
  const [busy, setBusy] = useState<'' | 'preview' | 'start'>('');
  const [job, setJob] = useState<AssemblyStatus | null>(null);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  const add = (more: MediaItem[]) => {
    const known = new Set(rows.map(r => r.item.path));
    const next = localVideos(more).filter(i => !known.has(i.path)).slice(0, ASSEMBLY_MAX - rows.length)
      .map((item): Row => ({ id: ++count.current, item, label: item.name.replace(/\.[^.]+$/, ''), info: null, error: '' }));
    if (!next.length) return;
    setRows(old => [...old, ...next]);
    // One by one, so one unreadable file does not hide the others.
    for (const row of next) inspectFinishClips([row.item.path!]).then(
      ([info]) => { if (alive.current) setRows(old => old.map(r => r.id === row.id ? { ...r, info } : r)); },
      e => { if (alive.current) setRows(old => old.map(r => r.id === row.id ? { ...r, error: say(e) } : r)); });
  };
  const opened = useRef(false);
  useEffect(() => { if (!opened.current) { opened.current = true; add(items); } }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const change = (id: number, label: string) => setRows(old => old.map(r => r.id === id ? { ...r, label } : r));
  const remove = (id: number) => { setRows(old => old.filter(r => r.id !== id)); if (sound === id) setSound('first'); };
  const move = (index: number, by: number) => setRows(old => { const next = [...old]; const [row] = next.splice(index, 1); next.splice(index + by, 0, row); return next; });
  const choose = async () => { try { add(await pickVideos(t('videoAssembly.add'))); } catch (e) { setError(say(e)); } };

  const complete = rows.length >= ASSEMBLY_MIN && rows.every(r => r.info);
  const hearable = rows.filter(r => r.info?.hasAudio);
  const heard = sound === 'first' ? hearable[0]?.id ?? 'none' : sound === 'mix' && !hearable.length ? 'none' : sound;
  const request: AssemblyRequest | null = complete ? {
    clips: rows.map(r => ({ path: r.item.path!, label: labels ? r.label : '' })),
    layout, columns, fit, shape, maxEdge, length, ...(labels ? { labels: { position, size } } : {}),
    sound: heard === 'none' || heard === 'mix' ? { kind: heard } : { kind: 'clip', index: Math.max(0, rows.findIndex(r => r.id === heard)) },
    quality, encoder,
  } : null;
  const requestKey = request ? JSON.stringify(request) : '';
  useEffect(() => {
    setVerdict(null); setError(''); setStill('');
    if (!requestKey || !native) return;
    let current = true;
    const timer = setTimeout(() => { planAssembly(JSON.parse(requestKey)).then(v => { if (current) setVerdict(v); }, e => { if (current) setError(say(e)); }); }, 250);
    return () => { current = false; clearTimeout(timer); };
  }, [requestKey, native]); // eslint-disable-line react-hooks/exhaustive-deps
  // The export outlives this window: pick it up again, and poll while it runs.
  const running = job?.state === 'running';
  const follow = () => void assemblyStatus().then(s => { if (alive.current && s) setJob(s); }, () => {});
  useEffect(() => { if (native) follow(); }, [native]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(follow, 500);
    return () => clearInterval(timer);
  }, [running]); // eslint-disable-line react-hooks/exhaustive-deps
  const run = async () => {
    if (!request) return;
    setBusy('start'); setError('');
    try { const status = await startAssembly(request, t('videoAssembly.saveTitle')); if (alive.current && status) setJob(status); }
    catch (e) { if (alive.current) setError(say(e)); }
    finally { if (alive.current) setBusy(''); }
  };
  const latest = useRef(requestKey);
  latest.current = requestKey;
  const preview = async () => {
    if (!request || !verdict) return;
    const asked = requestKey;
    setBusy('preview'); setError('');
    // The middle of the film; a clip that has ended by then shows its last frame, as in the file.
    try { const path = await previewAssembly(request, verdict.seconds / 2); if (alive.current && latest.current === asked) setStill(convertFileSrc(path)); }
    catch (e) { if (alive.current) setError(say(e)); }
    finally { if (alive.current) setBusy(''); }
  };
  const select = <T extends string | number>(name: string, value: T, options: readonly { value: T; label: string }[], set: (value: T) => void, hint?: string) =>
    <label className="video-tool-field" title={hint}>{t(`videoAssembly.${name}`)}
      <select data-assembly={name} value={value} disabled={running} onChange={e => { const next = options.find(o => String(o.value) === e.target.value); if (next) set(next.value); }}>
        {options.map(o => <option key={o.value} value={o.value}>{o.label}</option>)}
      </select></label>;
  const named = <T extends string>(prefix: string, values: readonly T[]) => values.map(value => ({ value, label: t(`${prefix}.${value}`) }));
  return <VideoToolWindow title={t('videoAssembly.title')} onClose={onClose} data-video-assembly>
    <div className="video-assembly">
      <section className="video-assembly-clips" aria-label={t('videoAssembly.clips')}>
        <div className="video-tool-row">
          <button type="button" className="wb-dock-action" data-assembly-add disabled={!native || running || rows.length >= ASSEMBLY_MAX} onClick={() => void choose()}>{t('videoAssembly.add')}</button>
          <span className="field-help">{t('videoAssembly.order')}</span>
        </div>
        {rows.length === 0 && <p className="empty-note">{t('videoAssembly.empty')}</p>}
        <ol>{rows.map((row, i) => <li key={row.id} data-assembly-clip>
          <div className="video-assembly-name"><strong title={row.item.path}>{i + 1}. {row.item.name}</strong>
            {row.info ? <span className="field-help">{`${row.info.width}×${row.info.height} · ${shortRate(rateOf(row.info.fpsNumerator, row.info.fpsDenominator))} fps · ${shortTime(row.info.seconds)}`}{!row.info.hasAudio && ` · ${t('videoTools.silent')}`}</span>
              : row.error ? <span className="error-message" role="alert">{row.error}</span> : <span className="field-help">{t('videoTools.reading')}</span>}</div>
          {labels && <input type="text" data-assembly-label maxLength={120} value={row.label} disabled={running} aria-label={t('videoAssembly.labelOf', { name: row.item.name })} placeholder={t('videoAssembly.label')} onChange={e => change(row.id, e.target.value)}/>}
          <span className="video-assembly-order">
            <button type="button" className="wb-dock-action" disabled={running || i === 0} aria-label={t('videoAssembly.earlier', { name: row.item.name })} title={t('videoAssembly.earlier', { name: row.item.name })} onClick={() => move(i, -1)}>↑</button>
            <button type="button" className="wb-dock-action" disabled={running || i === rows.length - 1} aria-label={t('videoAssembly.later', { name: row.item.name })} title={t('videoAssembly.later', { name: row.item.name })} onClick={() => move(i, 1)}>↓</button>
            <button type="button" className="wb-dock-action" disabled={running} aria-label={t('videoAssembly.remove', { name: row.item.name })} title={t('videoAssembly.remove', { name: row.item.name })} onClick={() => remove(row.id)}>✕</button>
          </span>
        </li>)}</ol>
      </section>
      <section className="video-assembly-settings" aria-label={t('videoAssembly.settings')}>
        <div className="video-tool-row">
          {select('layout', layout, named('videoAssembly.layout', assemblyLayouts), setLayout)}
          {layout === 'grid' && <label className="video-tool-field">{t('videoAssembly.columns')}<NumberField data-assembly="columns" min={1} max={ASSEMBLY_MAX} step={1} text={String(columns)} disabled={running} onCommit={v => { if (Number.isInteger(v)) setColumns(v); }}/></label>}
          {select('fit', fit, named('videoAssembly.fit', assemblyFits), setFit)}
          {select('shape', shape, assemblyShapes.map(value => ({ value, label: value === 'auto' ? t('videoAssembly.shape.auto') : value })), setShape)}
          {select('maxEdge', maxEdge, assemblyEdges.map(value => ({ value, label: `${value} px` })), setMaxEdge, t('videoAssembly.maxEdgeHint'))}
          {select('length', length, named('videoAssembly.length', ['longest', 'shortest'] as const), setLength)}
        </div>
        <div className="video-tool-row">
          <label className="video-tool-check"><input type="checkbox" data-assembly-labels checked={labels} disabled={running} onChange={e => setLabels(e.target.checked)}/>{t('videoAssembly.labels')}</label>
          {labels && select('position', position, named('videoAssembly.at', labelPositions), setPosition)}
          {labels && <label className="video-tool-slider">{t('videoAssembly.size', { value: size })}<input type="range" data-assembly-size min={2} max={20} value={size} disabled={running} onChange={e => setSize(Number(e.target.value))}/></label>}
        </div>
        <div className="video-tool-row">
          {select<string>('sound', String(heard), [{ value: 'none', label: t('videoAssembly.sound.none') }, ...(hearable.length > 1 ? [{ value: 'mix', label: t('videoAssembly.sound.mix', { count: hearable.length }) }] : []),
            ...hearable.map(r => ({ value: String(r.id), label: `${rows.indexOf(r) + 1}. ${r.item.name}` }))], v => setSound(v === 'none' || v === 'mix' ? v : Number(v)))}
          {select('quality', quality, assemblyQualities.map(value => ({ value, label: t(`studio.tve.finish.q.${value}`) })), setQuality)}
          {select('encoder', encoder, named('videoAssembly.encoder', ['auto', 'cpu'] as const), setEncoder, t('videoAssembly.encoderHint'))}
        </div>
        {verdict && <p className="field-help" role="status" data-assembly-verdict>{t('videoAssembly.verdict', { width: verdict.width, height: verdict.height, fps: shortRate(verdict.fps), length: shortTime(verdict.seconds) })}</p>}
        {!complete && rows.length < ASSEMBLY_MIN && <p className="field-help" role="status">{t('videoAssembly.needTwo')}</p>}
        <div className="video-tool-row">
          <button type="button" className="wb-dock-action" data-assembly-preview disabled={!verdict || busy !== ''} title={t('videoAssembly.previewHint')} onClick={() => void preview()}>{t(busy === 'preview' ? 'studio.tve.finish.previewing' : 'studio.tve.finish.preview')}</button>
          <button type="button" className="action-button" data-assembly-run disabled={!verdict || running || busy !== ''} title={t('videoAssembly.runHint')} onClick={() => void run()}>{t('videoAssembly.run')}</button>
          {running && <button type="button" className="wb-dock-action" data-assembly-stop onClick={() => void cancelAssembly(job.id)}>{t('studio.tve.finish.stop')}</button>}
          {running && <progress max={1} value={job.progress} aria-label={t('studio.tve.finish.progress')}/>}
        </div>
        {error && <p className="error-message" role="alert">{error}</p>}
        {job && <p className={job.state === 'failed' ? 'error-message' : 'field-help'} role={job.state === 'failed' ? 'alert' : 'status'} data-assembly-state={job.state}>
          {job.state === 'running' ? t('studio.tve.finish.running', { percent: Math.round(job.progress * 100) })
            : job.state === 'succeeded' ? t('videoAssembly.done', { path: job.path ?? '', encoder: job.encoder ?? 'AV1' })
              : job.state === 'cancelled' ? t('studio.tve.finish.cancelled') : t('studio.tve.finish.failed', { error: say(job.error ?? '') })}</p>}
        {job?.state === 'succeeded' && job.path && <div className="video-tool-row">
          <button type="button" className="wb-dock-action" data-assembly-reveal onClick={() => void invoke('native_media_reveal', { path: job.path }).catch(e => setError(say(e)))}>{revealLabel(t('media.reveal'))}</button>
          <button type="button" className="wb-dock-action" onClick={() => openVideoTool('compare', [videoItem(job.path!)])}>{t('videoCompare.open')}</button></div>}
        {still && <img className="video-assembly-still" src={still} alt={t('videoAssembly.previewAlt')}/>}
      </section>
    </div>
  </VideoToolWindow>;
}
