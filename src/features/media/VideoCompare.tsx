import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import type { MediaItem } from '../../lib/media';
import { rateOf } from '../../lib/frameStep';
import { isBoolean, oneOf, usePref } from '../../lib/preferences';
import { inspectFinishClips, type FinishClipInfo } from '../../lib/tveFinish';
import { openVideoTool, pickVideos, shortRate, shortTime, siblingVideos, videoToolError } from '../../lib/videoTools';
import { CompareView, type PairControl } from '../studio/CompareView';
import { NativeVideo, nativeVideo, type CompareMode, type NativeVideoControl, type NativeVideoStatus } from '../studio/NativeVideo';
import { FrameStepButtons } from '../studio/WebFrameVideo';
import { VideoToolWindow } from './VideoToolWindow';

const modes: readonly CompareMode[] = ['side', 'wipe', 'blend', 'difference'];
type Slot = 0 | 1;
const letters = ['A', 'B'] as const;
const start: NativeVideoStatus = { position: 0, duration: 0, width: 0, height: 0, paused: true, muted: false, volume: 100 };
const rate = (i: FinishClipInfo) => rateOf(i.fpsNumerator, i.fpsDenominator);

/**
 * Two local videos on one clock (PLAN R-01): side by side, wipe, blend or difference, with seek, frame steps and the sound of
 * either. One libmpv player shows both on Linux; elsewhere `CompareView` layers two web players. Files are only read.
 */
export function VideoCompare({ items, onClose }: { items: MediaItem[]; onClose: () => void }) {
  const { t } = useI18n();
  const [slots, setSlots] = useState<(MediaItem | null)[]>([items[0] ?? null, items[1] ?? null]);
  const [facts, setFacts] = useState<{ key: string; clips: FinishClipInfo[] } | null>(null);
  const [error, setError] = useState('');
  const [near, setNear] = useState<MediaItem[]>([]);
  const [mode, setMode] = usePref<CompareMode>('video.compare.mode', 'side', oneOf(...modes));
  const [loop, setLoop] = usePref<boolean>('video.compare.loop', false, isBoolean);
  const [amounts, setAmounts] = useState<Record<CompareMode, number>>({ side: 0.5, wipe: 0.5, blend: 0.5, difference: 0 });
  const [fit, setFit] = useState(0);
  const [heard, setHeard] = useState<'a' | 'b' | 'off' | null>(null);
  const [volume, setVolume] = useState(100);
  const [status, setStatus] = useState<NativeVideoStatus>(start);
  const nativeControl = useRef<NativeVideoControl | null>(null), webControl = useRef<PairControl | null>(null);
  const control = () => nativeVideo() ? nativeControl.current : webControl.current;
  const at = useRef(0);
  const [a, b] = slots;
  const key = a?.path && b?.path ? `${a.path}\n${b.path}` : '';
  useEffect(() => {
    setFacts(null); setError(''); setStatus(start); setHeard(null); at.current = 0;
    if (!key) return;
    let alive = true;
    inspectFinishClips(key.split('\n')).then(clips => { if (alive) setFacts({ key, clips }); }, e => { if (alive) setError(videoToolError(e, t)); });
    return () => { alive = false; };
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  // The folder of the first chosen video offers the other side without a dialog.
  const beside = (a ?? b)?.path;
  useEffect(() => {
    if (!beside) { setNear([]); return; }
    let alive = true;
    siblingVideos(beside).then(list => { if (alive) setNear(list); }, () => { if (alive) setNear([]); });
    return () => { alive = false; };
  }, [beside]);
  const put = (slot: Slot, item: MediaItem) => setSlots(old => old.map((x, i) => i === slot ? item : x));
  const choose = async (slot: Slot) => {
    try {
      const picked = await pickVideos(t('videoCompare.choose', { side: letters[slot] }));
      if (picked.length > 1) setSlots([picked[0], picked[1]]); else if (picked[0]) put(slot, picked[0]);
    } catch (e) { setError(videoToolError(e, t)); }
  };
  const clips = facts?.key === key ? facts.clips : null;
  const sound = heard ?? (clips?.[0].hasAudio ? 'a' : clips?.[1].hasAudio ? 'b' : 'off');
  const fps = clips ? Math.max(...clips.map(rate)) : 0;
  const larger = clips && (clips[1].width * clips[1].height > clips[0].width * clips[0].height ? clips[1] : clips[0]);
  const aspect = larger ? larger.width / larger.height : 16 / 9;
  const notes = clips ? [
    clips[0].width !== clips[1].width || clips[0].height !== clips[1].height ? t('videoCompare.note.size') : '',
    Math.abs(rate(clips[0]) - rate(clips[1])) > 0.01 ? t('videoCompare.note.fps', { fps: shortRate(fps) }) : '',
    Math.abs(clips[0].seconds - clips[1].seconds) > 0.05 ? t('videoCompare.note.length', { side: letters[clips[0].seconds < clips[1].seconds ? 0 : 1] }) : '',
  ].filter(Boolean) : [];
  const amount = amounts[mode], setAmount = (value: number) => setAmounts(old => ({ ...old, [mode]: value }));
  const report = (next: NativeVideoStatus) => {
    // A reopening player first reports nothing at all; the place to go on from is the last real one.
    if (next.duration > 0) at.current = next.position;
    setStatus(next);
    // The divider can also be dragged on the native picture.
    const shown = next.compare?.amount;
    if (nativeVideo() && mode === 'wipe' && shown !== undefined && Date.now() - touched.current > 500 && Math.abs(shown - amounts.wipe) > 0.001) setAmounts(old => ({ ...old, wipe: shown }));
  };
  const touched = useRef(0);
  const slide = (value: number) => { touched.current = Date.now(); setAmount(value); };
  const playing = !status.paused;
  const toggle = () => { if (playing) control()?.pause(); else control()?.play(); };
  const root = useRef<HTMLDivElement>(null);
  const toggleRef = useRef(toggle);
  toggleRef.current = toggle;
  useEffect(() => {
    const space = (e: KeyboardEvent) => {
      if (e.key !== ' ' || e.defaultPrevented || (e.target instanceof Element && e.target.closest('button, select, input:not([type="range"])'))) return;
      e.preventDefault(); toggleRef.current();
    };
    window.addEventListener('keydown', space);
    return () => window.removeEventListener('keydown', space);
  }, []);
  const ready = !!clips && status.duration > 0 && !status.error;
  // Repeat reopens the native player, which starts at full volume.
  useEffect(() => { if (ready && volume !== 100) control()?.setVolume(volume); }, [ready]); // eslint-disable-line react-hooks/exhaustive-deps
  const position = Math.min(status.position, status.duration);
  const zoom = status.compare?.zoom ?? 1;
  const label = a && b ? t('videoCompare.label', { a: a.name, b: b.name }) : t('videoCompare.title');
  const fill = (part: number) => ({ '--progress': `${part * 100}%` } as CSSProperties);
  return <VideoToolWindow title={t('videoCompare.title')} onClose={onClose} data-video-compare tools={<>
    <div className="video-tool-choice" role="group" aria-label={t('videoCompare.view')}>
      {modes.map(m => <button key={m} type="button" data-compare-mode={m} aria-pressed={mode === m} title={t(`videoCompare.mode.${m}Hint`)} onClick={() => setMode(m)}>{t(`videoCompare.mode.${m}`)}</button>)}
    </div>
    {mode !== 'side' && <label className="video-tool-slider">{t(`videoCompare.amount.${mode}`)}
      <input type="range" data-compare-amount min={0} max={1} step="any" value={amount} aria-valuetext={mode === 'difference' ? `×${(1 + 15 * amount).toFixed(1)}` : `${Math.round(amount * 100)} %`} onChange={e => slide(Number(e.target.value))}/></label>}
    <button type="button" data-compare-fit disabled={zoom <= 1} title={t('videoCompare.fitHint')} onClick={() => setFit(n => n + 1)}>{t('videoCompare.fit', { zoom: Math.round(zoom * 100) })}</button>
    <button type="button" data-compare-swap disabled={!a && !b} title={t('videoCompare.swapHint')} onClick={() => setSlots([b, a])}>{t('videoCompare.swap')}</button>
    <button type="button" data-compare-assemble disabled={!a || !b} title={t('videoAssembly.openHint')} onClick={() => openVideoTool('assemble', [a!, b!])}>{t('videoAssembly.open')}</button>
  </>}>
    <div ref={root} className="video-compare">
      <div className="video-compare-sources">
        {([0, 1] as const).map(slot => {
          const item = slots[slot], clip = clips?.[slot], other = slots[1 - slot]?.path;
          const choices = near.filter(n => n.path !== other && n.path !== item?.path);
          return <div key={slot} className="video-compare-source" data-compare-source={letters[slot]}>
            <strong>{letters[slot]}</strong>
            <select aria-label={t('videoCompare.source', { side: letters[slot] })} title={item?.path} value={item?.path ?? ''} onChange={e => { const next = near.find(n => n.path === e.target.value); if (next) put(slot, next); }}>
              {item ? <option value={item.path}>{item.name}</option> : <option value="">{t('videoCompare.pick')}</option>}
              {choices.map(n => <option key={n.path} value={n.path}>{n.name}</option>)}
            </select>
            <button type="button" className="wb-dock-action" data-compare-choose={letters[slot]} onClick={() => void choose(slot)}>{t('videoCompare.browse')}</button>
            {clip && <span className="field-help">{`${clip.width}×${clip.height} · ${shortRate(rate(clip))} fps · ${shortTime(clip.seconds)}`}{!clip.hasAudio && ` · ${t('videoTools.silent')}`}</span>}
          </div>;
        })}
      </div>
      {error && <p className="error-message" role="alert">{error}</p>}
      <div className="video-compare-stage">
        {!key ? <p className="empty-note">{t('videoCompare.empty')}</p>
          : clips && (nativeVideo()
            ? <NativeVideo key={key} source={{ path: a!.path! }} label={label} frameStep loop={loop} resume={at.current} controlRef={nativeControl} onStatus={report} controls={<></>}
                compare={{ path: b!.path!, mode, amount, fit, sound }}/>
            : <CompareView key={key} video original={a!.src} originalAlt={`A · ${a!.name}`} edited={b!.src} editedAlt={`B · ${b!.name}`} dividerLabel={t('videoCompare.amount.wipe')}
                onError={() => setError(t('videoCompare.unplayable'))}
                pair={{ mode, amount, onAmount: slide, fit, sound, volume, loop, fps, aspect, controlRef: webControl, onStatus: report }}/>)}
      </div>
      {notes.length > 0 && <p className="field-help video-compare-notes" role="note">{notes.join(' ')}</p>}
      <div className="native-video-controls video-compare-controls">
        <button type="button" data-compare-play disabled={!ready} title={t(playing ? 'studio.video.pause' : 'studio.video.play')} aria-label={t(playing ? 'studio.video.pause' : 'studio.video.play')} onClick={toggle}><svg viewBox="0 0 24 24" aria-hidden="true">{playing ? <path d="M8 5v14M16 5v14" strokeWidth="4"/> : <path d="m8 5 11 7-11 7Z" fill="currentColor" stroke="none"/>}</svg></button>
        <FrameStepButtons enabled={ready && fps > 0} onStep={frames => control()?.step(frames)}/>
        <input className="native-video-seek" data-compare-seek type="range" aria-label={t('studio.video.seek')} aria-valuetext={`${shortTime(position)} / ${shortTime(status.duration)}`} min={0} max={status.duration || 0} step="any" value={position} style={fill(status.duration ? position / status.duration : 0)} disabled={!ready} onChange={e => control()?.seek(Number(e.target.value))}/>
        <span className="native-video-time">{shortTime(position)} / {shortTime(status.duration)}</span>
        {fps > 0 && <span className="native-video-frame" data-frame-counter>{t('studio.video.frame', { frame: String(Math.floor(position * fps + 1e-6) + 1) })}</span>}
        <label className="video-tool-field">{t('videoCompare.sound')}
          <select data-compare-sound value={sound} disabled={!clips} onChange={e => setHeard(e.target.value as 'a' | 'b' | 'off')}>
            {(['a', 'b'] as const).map((side, i) => <option key={side} value={side} disabled={!clips?.[i].hasAudio}>{letters[i]}{clips && !clips[i].hasAudio ? ` (${t('videoTools.silent')})` : ''}</option>)}
            <option value="off">{t('videoCompare.soundOff')}</option>
          </select></label>
        <input className="native-video-volume" type="range" aria-label={t('studio.video.volume')} aria-valuetext={`${volume}%`} min={0} max={100} value={volume} style={fill(volume / 100)} disabled={sound === 'off'} onChange={e => { const next = Number(e.target.value); setVolume(next); control()?.setVolume(next); }}/>
        <label className="video-tool-check"><input type="checkbox" data-compare-loop checked={loop} onChange={e => setLoop(e.target.checked)}/>{t('videoCompare.loop')}</label>
      </div>
    </div>
  </VideoToolWindow>;
}
