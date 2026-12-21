import { useEffect, useReducer, useRef, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { normalizedMediaPath, type MediaDeletion, type MediaItem, type MediaRelocation } from '../../lib/media';
import { readPref } from '../../lib/preferences';
import { inspectFinishClips } from '../../lib/tveFinish';
import { buildPlan, emptyPlan, enhanceChips, itemChips, planReducer, type PlanChip } from '../../lib/tvePlan';
import type { RecipeAllowlist } from '../../lib/execution';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { TvePostControls, defaultTve, isTvePref } from './TvePostControls';

type Inspection = { seconds: number; hasAudio: boolean } | 'error';

/**
 * TVE processing queue (PLAN P-09b1): lists the queued videos with their planned processing as a chip line,
 * lets the user set per-item decisions (trim, enhance snapshot, merge group, sound) and shows the run counts.
 * Nothing runs from here yet — the Process button stays disabled until a later slice.
 */
export function TveQueue({ picked, endpoint = '' }: { picked: MediaItem | null; endpoint?: string }) {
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
  const chipLine = (chips: PlanChip[]) => chips.map(c => t(c.key, c.values)).join(' · ');
  const add = () => {
    if (!picked || picked.media !== 'video' || !picked.path) return;
    const key = `p${state.next}`;
    const path = picked.path;
    dispatch({ type: 'add', items: [{ path, name: picked.name }] });
    void inspectFinishClips([path]).then(
      ([info]) => setInfos(old => ({ ...old, [key]: { seconds: info.seconds, hasAudio: info.hasAudio } })),
      () => setInfos(old => ({ ...old, [key]: 'error' })),
    );
  };
  // Files deleted or moved elsewhere in DEAS leave or follow the queue, as in Finish.
  useEffect(() => {
    // Compare normalized on both sides (separators/case on Windows), then drop the stored paths that matched.
    const removed = (event: Event) => { const gone = new Set((event as CustomEvent<MediaDeletion>).detail.deleted.map(normalizedMediaPath)); const paths = current.current.items.filter(i => gone.has(normalizedMediaPath(i.path))).map(i => i.path); if (paths.length) dispatch({ type: 'removePaths', paths }); };
    const moved = (event: Event) => { const m = (event as CustomEvent<MediaRelocation>).detail; dispatch({ type: 'relocate', from: m.oldPath, to: m.path }); };
    window.addEventListener('deas-media-deleted', removed);
    window.addEventListener('deas-media-relocated', moved);
    return () => { window.removeEventListener('deas-media-deleted', removed); window.removeEventListener('deas-media-relocated', moved); };
  }, []);
  return <section className="tve-panel tve-queue" data-tve-queue aria-label={t('studio.tve.queue.title')}>
    <h3>{t('studio.tve.queue.title')}</h3>
    <p className="field-help">{t('studio.tve.queue.help')}</p>
    <button type="button" className="wb-dock-action" data-tve-queue-add disabled={!(picked?.media === 'video' && picked.path)} onClick={add}>{t('studio.tve.queue.add')}</button>
    {!state.items.length ? <p className="field-help">{t('studio.tve.queue.empty')}</p> :
    <ol className="tve-queue-items" aria-label={t('studio.tve.queue.title')}>
      {state.items.map((item, i) => {
        const info = infos[item.key];
        const isOpen = open === item.key;
        const cut = item.cut;
        return <li key={item.key} data-tve-queue-item={item.name}>
          <button type="button" aria-expanded={isOpen} data-tve-queue-summary onClick={() => setOpen(isOpen ? null : item.key)}>
            {i + 1}. {item.name}
            <span className="tve-queue-chips">{itemChips(item, state).length ? chipLine(itemChips(item, state)) : t('studio.tve.queue.nothing')}</span>
          </button>
          <span className="tve-queue-order">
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
              <label title={info && info !== 'error' && !info.hasAudio ? t('studio.tve.finish.noSound') : undefined}><input type="checkbox" checked={item.audio} disabled={!!info && info !== 'error' && !info.hasAudio} onChange={e => dispatch({ type: 'audio', key: item.key, audio: e.target.checked })} />{t('studio.tve.finish.sound')}</label>
            </fieldset>
          </div>}
        </li>;
      })}
    </ol>}
    <div className="tve-queue-run" data-tve-queue-run>
      <label><input type="checkbox" data-tve-queue-watermark checked={state.watermark} onChange={e => dispatch({ type: 'watermark', on: e.target.checked })} />{t('studio.tve.queue.watermark')}</label>
      <p className="field-help">{t('studio.tve.queue.counts', { enhance: plan.enhance.length, exports: plan.finish.length, idle: plan.idle.length })}</p>
      <button type="button" className="action-button" data-tve-queue-process disabled title={t('studio.tve.queue.processPending')}>{t('studio.tve.queue.process')}</button>
    </div>
  </section>;
}