import { useRef, useState, type ReactEventHandler } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { analysisError, clipFrame } from '../../lib/analysis';
import { frameAt } from '../../lib/frameStep';
import { describeMedia, itemFromEntry, type MediaItem } from '../../lib/media';
import type { MediaAction } from '../media/MediaLibrary';
import { NativeVideo, nativeVideo } from './NativeVideo';
import { WebFrameVideo } from './WebFrameVideo';

const fileSrc = (path: string) => (isTauri() ? convertFileSrc(path) : path);

/** The exact FFmpeg frame `index` copied into Input (no-clobber), as a media item Generate can use. Same path as FramePicker's sends. */
export async function frameToInput(video: string, index: number, count: number): Promise<MediaItem> {
  const copied = await invoke<string>('native_media_copy_in', { path: await clipFrame(video, index, count), from: video });
  const described = (await describeMedia([copied])).map(itemFromEntry).find(Boolean);
  return described ?? { name: copied.split(/[\\/]/).pop() ?? 'frame.png', path: copied, src: fileSrc(copied), media: 'image' };
}

/**
 * A local video with frame stepping (PLAN L-07 F2b): the native player on Linux, `WebFrameVideo` elsewhere. With `frameActions`
 * (Generate's own actions for a picture, the ones the Analysis frame picker offers) a row under the player sends the frame on
 * screen: it is extracted by number with FFmpeg, copied into Input and handed to the chosen action. Nothing is sent before a click.
 */
export function StepVideo({ path, src, label, active = true, autoPlay = false, loop = false, onError, frameActions, onSize }: {
  path: string; src: string | undefined; label: string; active?: boolean; autoPlay?: boolean; loop?: boolean;
  onError?: ReactEventHandler<HTMLVideoElement>;
  frameActions?: (item: MediaItem) => MediaAction[];
  onSize?: (width: number, height: number) => void;
}) {
  const { t } = useI18n();
  const at = useRef({ position: 0, fps: 0, duration: 0 });
  const [index, setIndex] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<{ text: string; error: boolean } | null>(null);
  const moved = (position: number, fps: number, duration: number) => {
    at.current = { position, fps, duration };
    setIndex(fps > 0 ? frameAt(position, fps) : null);
  };
  const placeholder: MediaItem = { name: `${label}-f${(index ?? 0) + 1}.png`, path: `${path}.frame-${(index ?? 0) + 1}.png`, src: '', media: 'image' };
  const sends = index !== null && frameActions ? frameActions(placeholder) : [];
  const send = async (slot: number) => {
    const wanted = sends[slot]?.label ?? '';
    const { position, fps, duration } = at.current;
    if (!(fps > 0)) return;
    const frame = frameAt(position, fps);
    setBusy(true); setNote(null);
    try {
      const count = Math.max(frame + 1, Math.ceil(duration * fps));
      const item = await frameToInput(path, frame, count);
      const action = frameActions?.(item)[slot];
      if (!action || action.label !== wanted) throw new Error(t('analysis.frames.sendGone'));
      if (action.blocked) throw new Error(action.blocked);
      action.onClick();
      setNote({ text: t('analysis.frames.sent', { action: wanted, frame: String(frame + 1) }), error: false });
    } catch (e) {
      setNote({ text: analysisError(e), error: true });
    } finally { setBusy(false); }
  };
  const player = nativeVideo()
    ? <NativeVideo key={path} source={{ path }} label={label} active={active} autoPlay={autoPlay} loop={loop} frameStep onSize={onSize}
        onStatus={s => moved(s.position, s.fps ?? 0, s.duration)}/>
    : <WebFrameVideo key={path} path={path} src={src} label={label}
        onPosition={(position, fps) => moved(position, fps, at.current.duration)}
        video={{ autoPlay, loop, onError, onLoadedMetadata: e => { at.current.duration = e.currentTarget.duration || 0; onSize?.(e.currentTarget.videoWidth, e.currentTarget.videoHeight); } }}/>;
  if (!frameActions) return player;
  return <div className="step-video" data-step-video>
    {player}
    {sends.length > 0 && <div className="step-video-sends" role="group" aria-label={t('studio.video.frameSends', { frame: String((index ?? 0) + 1) })}>
      <span className="field-help">{t('studio.video.frameSends', { frame: String((index ?? 0) + 1) })}</span>
      {sends.map((a, i) => <button key={a.label} type="button" className="wb-dock-action" data-frame-send={i} disabled={busy || !!a.blocked} title={a.blocked || a.hint} onClick={() => void send(i)}>{a.label}</button>)}
    </div>}
    {note && <p className={note.error ? 'error-message' : 'media-help'} role={note.error ? 'alert' : 'status'}>{note.text}</p>}
  </div>;
}
