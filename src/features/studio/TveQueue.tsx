import { useEffect, useReducer, useRef, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { normalizedMediaPath, sameMediaPath, type MediaDeletion, type MediaItem, type MediaRelocation } from '../../lib/media';
import { readPref } from '../../lib/preferences';
import { inspectFinishClips, type FinishClip, type FinishClipInfo } from '../../lib/tveFinish';
import { rateOf } from '../../lib/frameStep';
import { TrimStrip } from './TrimStrip';
import { FinishOutput, TrimmedPreview, readFinishSettings } from './TveFinish';
import { runPlan, type ItemRun, type RunDeps } from '../../lib/tveRun';
import { pollWorkbench, readCurrentWorkbench, runWorkbenchJob, stopWorkbenchJob, withdrawWorkbenchRun, type JobStatus } from '../../lib/jobs';
import { inspectVideoPostPath, uploadVideoPostSource } from '../../lib/videoPost';
import { cancelFinish, finishStatus, startFinish } from '../../lib/tveFinish';
import { defaultVideoOutput, isVideoOutput, type VideoOutput } from '../../lib/videoIntent';
import { announceWorkbenchAdmission } from '../../lib/workbenchEvents';
import { jobOutputPath } from '../../lib/wizards';
import { buildPlan, emptyPlan, enhanceChips, itemChips, planReducer, type FinishStep, type PlanChip } from '../../lib/tvePlan';
import type { RecipeAllowlist } from '../../lib/execution';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { TvePostControls, defaultTve, isTvePref, rtxHardware, toVideoPost, usesRtx } from './TvePostControls';

type Inspection = FinishClipInfo | 'error';

/** The enhance job's final video: the audio-processed copy when there is one, else its last video output. */
export function finalVideo(job: JobStatus): string | undefined {
  const videos = job.outputs.filter(o => !o.format || o.format.startsWith('video/'));
  const pick = videos.find(o => o.role === 'processed') ?? videos.filter(o => o.role !== 'original').at(-1) ?? videos.at(-1);
  return pick ? jobOutputPath(job, pick) : undefined;
}
// Millisecond precision, like Finish: frame-exact cuts must not drift.
const round = (v: number) => Math.round(v * 1000) / 1000;

/**
 * TVE processing queue (PLAN P-09b1): lists the queued videos with their planned processing as a chip line,
 * lets the user set per-item decisions (trim, enhance snapshot, merge group, sound) and shows the run counts.
 * Exports (P-09b2b) go through Finish's output half per merge group or single video; Process (running the
 * planned enhancement first) stays disabled until P-09c, so exports use the original videos.
 * `incoming`: Media's "Send to TVE Finish" — several videos sent together become one merge group, as Finish joined them.
 */
export function TveQueue({ picked, endpoint = '', incoming }: { picked: MediaItem | null; endpoint?: string; incoming?: { items: MediaItem[]; n: number } }) {
  const { t } = useI18n();
  const [state, dispatch] = useReducer(planReducer, emptyPlan);
  const [choices, setChoices] = useState<RecipeAllowlist | null>(null);
  const reading = useRef(false);
  useEffect(() => { reading.current = false; setChoices(null); }, [endpoint]);
  const loadChoices = () => { if (!isTauri() || choices || reading.current || !endpoint.trim()) return; reading.current = true; void checkRecipePrerequisites(endpoint).then(v => setChoices(v.allowlist), () => undefined).finally(() => { reading.current = false; }); };
  const [infos, setInfos] = useState<Record<string, Inspection>>({});
  const [open, setOpen] = useState<string | null>(null);
  const current = useRef(state); current.current = state;
  const plan = buildPlan(state);
  // P-09c: Process runs the plan (tveRun.ts); one run at a time, Stop ends it, editing is locked meanwhile.
  const [runs, setRuns] = useState<Record<string, ItemRun>>({});
  const [running, setRunning] = useState(false);
  const signal = useRef({ stopped: false });
  const known = (keys: string[]) => keys.every(k => { const i = infos[k]; return i && i !== 'error'; });
  /** Why a run cannot start, or '' when it can (`only` = one item's own run). */
  const blocked = (only?: string): string => {
    const p = buildPlan(state, only);
    const keys = [...p.enhance.map(s => s.item.key), ...p.finish.flatMap(s => s.items.map(i => i.key))];
    if (!isTauri()) return t('studio.tve.queue.processNative');
    if (!keys.length) return t('studio.tve.queue.processNothing');
    if (!known(keys)) return t('studio.tve.queue.processReading');
    if (p.enhance.length && !endpoint.trim()) return t('studio.tve.queue.processBackend');
    if (!rtxHardware(choices) && p.enhance.some(s => usesRtx(s.item.enhance!))) return t('studio.tve.post.rtxHardwareOff');
    return '';
  };
  const process = async (only?: string) => {
    if (running || blocked(only)) return;
    const p = buildPlan(state, only);
    const okInfos: Record<string, { seconds: number; hasAudio: boolean }> = {};
    for (const [k, v] of Object.entries(infos)) if (v !== 'error') okInfos[k] = { seconds: v.seconds, hasAudio: v.hasAudio };
    const { imageFormat, imageCompression, ...output } = readPref<VideoOutput>('studio.tve.output', defaultVideoOutput, isVideoOutput); void imageFormat; void imageCompression;
    let ticket = '';
    const deps: RunDeps = {
      inspect: path => inspectVideoPostPath(path),
      upload: sourceId => uploadVideoPostSource(endpoint, sourceId),
      epoch: async () => (await readCurrentWorkbench()).admissionEpoch,
      submit: async (intent, epoch) => { ticket = crypto.randomUUID(); const job = await runWorkbenchJob(endpoint, intent, epoch, ticket); announceWorkbenchAdmission(); return job; },
      withdraw: () => withdrawWorkbenchRun(ticket),
      poll: async () => (await pollWorkbench()).jobs,
      stopJob: job => stopWorkbenchJob(job),
      outputPath: finalVideo,
      measure: async path => (await inspectFinishClips([path]))[0].seconds,
      startFinish: request => startFinish(request, t('studio.tve.finish.saveTitle')),
      finishStatus: () => finishStatus(),
      cancelFinish: id => cancelFinish(id),
      wait: ms => new Promise(resolve => setTimeout(resolve, ms)),
      seed: () => Math.floor(Math.random() * 2 ** 32),
    };
    signal.current = { stopped: false };
    setRuns({}); setRunning(true);
    try {
      await runPlan(p, { output: output as VideoOutput, videoPost: pref => toVideoPost(pref), infos: okInfos, ...readFinishSettings() }, deps,
        (key, run) => setRuns(old => ({ ...old, [key]: run })), signal.current);
    } finally { setRunning(false); }
  };
  const runLabel = (run: ItemRun) => t(`studio.tve.queue.run.${run.state}`, { percent: Math.round((run.progress ?? 0) * 100), error: run.error ?? '' });
  const chipLine = (chips: PlanChip[]) => chips.map(c => t(c.key, c.values)).join(' · ');
  const [target, setTarget] = useState(0);
  const addItems = (media: MediaItem[], group?: string) => {
    const videos = media.filter(m => m.media === 'video' && m.path);
    if (!videos.length) return;
    const first = current.current.next;
    dispatch({ type: 'add', items: videos.map(v => ({ path: v.path!, name: v.name, exported: true })) });
    videos.forEach((v, i) => {
      const key = `p${first + i}`;
      if (group) dispatch({ type: 'group', key, group });
      void inspectFinishClips([v.path!]).then(
        ([info]) => setInfos(old => ({ ...old, [key]: info })),
        () => setInfos(old => ({ ...old, [key]: 'error' })),
      );
    });
  };
  const add = () => { if (picked) addItems([picked]); };
  const addRef = useRef(addItems); addRef.current = addItems;
  useEffect(() => {
    const items = incoming?.items ?? [];
    if (items.length) addRef.current(items, items.length > 1 ? t('studio.tve.queue.joinGroup', { n: incoming!.n }) : undefined);
  }, [incoming?.n]); // eslint-disable-line react-hooks/exhaustive-deps
  /** One export: its clips with trim and sound, or null while a clip is still being read or unreadable. */
  const clipsFor = (step: FinishStep | undefined): FinishClip[] | null => {
    if (!step) return null;
    const out: FinishClip[] = [];
    for (const item of step.items) {
      const info = infos[item.key];
      if (!info || info === 'error') return null;
      out.push({ path: item.path, start: item.cut?.start ?? 0, end: item.cut?.end ?? round(info.seconds), audio: item.audio && info.hasAudio });
    }
    return out;
  };
  const exportStep = plan.finish[Math.min(target, Math.max(0, plan.finish.length - 1))];
  // Files deleted or moved elsewhere in DEAS leave or follow the queue, as in Finish.
  useEffect(() => {
    // Compare normalized on both sides (separators/case on Windows), then drop the stored paths that matched.
    const removed = (event: Event) => { const gone = new Set((event as CustomEvent<MediaDeletion>).detail.deleted.map(normalizedMediaPath)); const paths = current.current.items.filter(i => gone.has(normalizedMediaPath(i.path))).map(i => i.path); if (paths.length) dispatch({ type: 'removePaths', paths }); };
    const moved = (event: Event) => { const m = (event as CustomEvent<MediaRelocation>).detail; current.current.items.filter(i => sameMediaPath(i.path, m.oldPath)).forEach(i => dispatch({ type: 'relocate', from: i.path, to: m.path })); };
    window.addEventListener('deas-media-deleted', removed);
    window.addEventListener('deas-media-relocated', moved);
    return () => { window.removeEventListener('deas-media-deleted', removed); window.removeEventListener('deas-media-relocated', moved); };
  }, []);
  return <section className="tve-panel tve-queue" data-tve-queue aria-label={t('studio.tve.queue.title')}>
    <h3>{t('studio.tve.queue.title')}</h3>
    <p className="field-help">{t('studio.tve.queue.help')}</p>
    <button type="button" className="wb-dock-action" data-tve-queue-add disabled={running || !(picked?.media === 'video' && picked.path)} onClick={add}>{t('studio.tve.queue.add')}</button>
    {!state.items.length ? <p className="field-help">{t('studio.tve.queue.empty')}</p> :
    <fieldset className="tve-queue-lock" disabled={running}><ol className="tve-queue-items" aria-label={t('studio.tve.queue.title')}>
      {state.items.map((item, i) => {
        const info = infos[item.key];
        const isOpen = open === item.key;
        const cut = item.cut;
        return <li key={item.key} data-tve-queue-item={item.name}>
          <button type="button" className="tve-queue-summary" aria-expanded={isOpen} data-tve-queue-summary onClick={() => setOpen(isOpen ? null : item.key)}>
            {i + 1}. {item.name}
            <span className="tve-queue-chips">{itemChips(item, state).length ? chipLine(itemChips(item, state)) : t('studio.tve.queue.nothing')}</span>
            {runs[item.key] && <span className="tve-queue-state" data-tve-queue-state={runs[item.key].state} role="status">{runLabel(runs[item.key])}</span>}
          </button>
          <span className="tve-queue-order">
            <button type="button" data-tve-queue-process-item aria-label={t('studio.tve.queue.processItem', { name: item.name })} title={blocked(item.key) || t('studio.tve.queue.processItem', { name: item.name })} disabled={running || !!blocked(item.key)} onClick={() => void process(item.key)}>▶</button>
            <button type="button" aria-label={t('studio.tve.finish.up', { name: item.name })} disabled={i === 0} onClick={() => dispatch({ type: 'move', key: item.key, by: -1 })}>↑</button>
            <button type="button" aria-label={t('studio.tve.finish.down', { name: item.name })} disabled={i === state.items.length - 1} onClick={() => dispatch({ type: 'move', key: item.key, by: 1 })}>↓</button>
            <button type="button" aria-label={t('studio.tve.finish.remove', { name: item.name })} onClick={() => dispatch({ type: 'remove', key: item.key })}>×</button>
          </span>
          {isOpen && <div className="tve-queue-stages">
            <fieldset>
              <legend>{t('studio.tve.queue.stage.cut')}</legend>
              {info === 'error' ? <p className="field-help" role="alert">{t('studio.tve.queue.inspectError')}</p>
                : info === undefined ? <p className="field-help" role="status">{t('studio.tve.queue.inspecting')}</p>
                : <>
                  <label><input type="checkbox" data-tve-queue-trim checked={cut !== null} onChange={e => dispatch({ type: 'cut', key: item.key, cut: e.target.checked ? { start: 0, end: info.seconds } : null })} />{t('studio.tve.queue.trim')}</label>
                  {cut && <>
                    <TrimStrip path={item.path} name={item.name} duration={info.seconds} fps={rateOf(info.fpsNumerator, info.fpsDenominator)} start={cut.start} end={cut.end} onChange={p => dispatch({ type: 'cut', key: item.key, cut: { start: round(p.trimStart), end: round(Math.min(p.trimEnd, info.seconds)) } })} />
                    <TrimmedPreview row={{ path: item.path, name: item.name, info, start: cut.start, end: cut.end }} disabled={false} onTrim={change => dispatch({ type: 'cut', key: item.key, cut: { start: change.start ?? cut.start, end: change.end ?? cut.end } })} />
                    <label>{t('studio.tve.finish.start')}<input type="number" min={0} max={info.seconds} step={0.1} value={cut.start} onChange={e => dispatch({ type: 'cut', key: item.key, cut: { start: Math.max(0, Math.min(Number(e.target.value) || 0, cut.end - 0.05)), end: cut.end } })} /></label>
                    <label>{t('studio.tve.finish.end')}<input type="number" min={0} max={info.seconds} step={0.1} value={cut.end} onChange={e => dispatch({ type: 'cut', key: item.key, cut: { start: cut.start, end: Math.min(info.seconds, Math.max(Number(e.target.value) || 0, cut.start + 0.05)) } })} /></label>
                  </>}
                </>}
            </fieldset>
            <fieldset>
              <legend>{t('studio.tve.queue.stage.enhance')}</legend>
              <label><input type="checkbox" data-tve-queue-enhance checked={item.enhance !== null} onChange={e => dispatch({ type: 'enhance', key: item.key, enhance: e.target.checked ? readPref('studio.tve.post', defaultTve, isTvePref) : null })} />{t('studio.tve.queue.enhanceCurrent')}</label>
              {item.enhance && <>
                <p className="field-help">{enhanceChips(item.enhance).length ? chipLine(enhanceChips(item.enhance)) : t('studio.tve.queue.enhanceNone')}</p>
                <TvePostControls value={item.enhance} onChange={next => dispatch({ type: 'enhance', key: item.key, enhance: next })} allow={choices} onRead={loadChoices} modelCard />
                <button type="button" className="wb-dock-action" data-tve-queue-enhance-reset onClick={() => dispatch({ type: 'enhance', key: item.key, enhance: readPref('studio.tve.post', defaultTve, isTvePref) })}>{t('studio.tve.queue.enhanceReset')}</button>
              </>}
            </fieldset>
            <fieldset>
              <legend>{t('studio.tve.queue.stage.assemble')}</legend>
              <label>{t('studio.tve.queue.group')}<input type="text" data-tve-queue-group maxLength={40} title={t('studio.tve.queue.groupHint')} key={`${item.key}:${item.group ?? ''}`} defaultValue={item.group ?? ''} onBlur={e => dispatch({ type: 'group', key: item.key, group: e.target.value })} onKeyDown={e => { if (e.key === 'Enter') e.currentTarget.blur(); }} /></label>
            </fieldset>
            <fieldset>
              <legend>{t('studio.tve.queue.stage.finish')}</legend>
              <label><input type="checkbox" data-tve-queue-export-item checked={item.exported} onChange={e => dispatch({ type: 'exported', key: item.key, exported: e.target.checked })} />{t('studio.tve.queue.exportItem')}</label>
              <label title={info && info !== 'error' && !info.hasAudio ? t('studio.tve.finish.noSound') : undefined}><input type="checkbox" checked={item.audio} disabled={!!info && info !== 'error' && !info.hasAudio} onChange={e => dispatch({ type: 'audio', key: item.key, audio: e.target.checked })} />{t('studio.tve.finish.sound')}</label>
            </fieldset>
          </div>}
        </li>;
      })}
    </ol></fieldset>}
    <div className="tve-queue-run" data-tve-queue-run>
      <p className="field-help">{t('studio.tve.queue.counts', { enhance: plan.enhance.length, exports: plan.finish.length, idle: plan.idle.length })}</p>
      <button type="button" className="action-button" data-tve-queue-process disabled={running || !!blocked()} title={blocked() || t('studio.tve.queue.processHint')} onClick={() => void process()}>{t('studio.tve.queue.process')}</button>
      {running && <button type="button" className="wb-dock-action" data-tve-queue-stop onClick={() => { signal.current.stopped = true; }}>{t('studio.tve.queue.stop')}</button>}
    </div>
    <div className="tve-queue-export" data-tve-queue-export>
      {plan.finish.length ? <label>{t('studio.tve.queue.exportTarget')}<select data-tve-queue-target value={Math.min(target, plan.finish.length - 1)} onChange={e => setTarget(Number(e.target.value))}>
        {plan.finish.map((step, i) => <option key={step.group ?? step.items[0].key} value={i}>{step.group ? t('studio.tve.queue.exportGroup', { group: step.group, count: step.items.length }) : step.items[0].name}</option>)}
      </select></label> : <p className="field-help">{t('studio.tve.queue.exportNone')}</p>}
      {plan.enhance.length > 0 && <p className="field-help">{t('studio.tve.queue.exportOriginals')}</p>}
      <p className="field-help">{t('studio.tve.queue.processHint')}</p>
      {/* Finish's own layout rules (one-line labels, rows, progress) are scoped under .tve-finish. */}
      <div className="tve-finish" data-tve-finish><FinishOutput clips={clipsFor(exportStep)} onWatermark={on => dispatch({ type: 'watermark', on })} /></div>
    </div>
  </section>;
}