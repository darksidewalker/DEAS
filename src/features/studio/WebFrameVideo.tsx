import { useEffect, useImperativeHandle, useRef, useState, type RefObject, type VideoHTMLAttributes } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { frameAt, rateOf, stepVideoElement, useFrameStepKeys } from '../../lib/frameStep';
import './nativeVideo.css';

type ClipFacts = { fpsNumerator: number; fpsDenominator: number };
/** Per-session frame rates by path (one ffprobe per file). */
const rates = new Map<string, number>();

/** The clip's frame rate from the native inspection TVE Finish already uses; 0 when unknown (browser preview, probe failure). */
export async function frameRate(path: string): Promise<number> {
  const known = rates.get(path);
  if (known !== undefined) return known;
  if (!isTauri()) return 0;
  try {
    const [clip] = await invoke<ClipFacts[]>('native_tve_finish_inspect', { paths: [path] });
    const fps = clip ? rateOf(clip.fpsNumerator, clip.fpsDenominator) : 0;
    rates.set(path, fps);
    return fps;
  } catch {
    return 0;
  }
}

/** ◀| and |▶: one frame back / forward (shared by the native and the web player). */
export function FrameStepButtons({ enabled, onStep }: { enabled: boolean; onStep: (frames: number) => void }) {
  const { t } = useI18n();
  return <>
    <button type="button" data-frame-step="-1" disabled={!enabled} title={t('studio.video.frameBack')} aria-label={t('studio.video.frameBack')} onClick={() => onStep(-1)}><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 5v14M18 5l-9 7 9 7Z"/></svg></button>
    <button type="button" data-frame-step="1" disabled={!enabled} title={t('studio.video.frameForward')} aria-label={t('studio.video.frameForward')} onClick={() => onStep(1)}><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M18 5v14M6 5l9 7-9 7Z"/></svg></button>
  </>;
}

/**
 * The web `<video>` path (Windows WebView2, browser) with frame stepping (PLAN L-07 F1): ◀|/|▶ buttons, a frame counter
 * and the shared `,`/`.`/Shift+←/→ keys. The native libmpv path is `NativeVideo` with `frameStep`.
 */
export function WebFrameVideo({ path, src, label, fps: knownFps, videoRef, video: attrs, onPosition }: {
  /** Undefined while the host still prepares the source (e.g. a blob copy): the element stays, only its source arrives. */
  path: string; src: string | undefined; label: string;
  /** The rate when the host already knows it (skips the probe). */
  fps?: number;
  /** The underlying element, for hosts that also seek/play it (TVE Finish's trimmed playback). */
  videoRef?: RefObject<HTMLVideoElement | null>;
  /** Extra `<video>` attributes (autoPlay, loop, muted, onEnded, data-*); `controls`/`preload` stay on. */
  video?: Omit<VideoHTMLAttributes<HTMLVideoElement>, 'src'> & Record<`data-${string}`, string | boolean | undefined>;
  /** Position and rate after every time update, seek or step (for Set start/end here). */
  onPosition?: (seconds: number, fps: number) => void;
}) {
  const { t } = useI18n();
  const root = useRef<HTMLDivElement>(null), video = useRef<HTMLVideoElement>(null);
  useImperativeHandle(videoRef, () => video.current as HTMLVideoElement);
  const [probed, setProbed] = useState(0), [frame, setFrame] = useState(0);
  const fps = knownFps && knownFps > 0 ? knownFps : probed;
  useEffect(() => {
    let alive = true;
    setProbed(0); setFrame(0);
    if (!(knownFps && knownFps > 0)) void frameRate(path).then(rate => { if (alive) setProbed(rate); });
    return () => { alive = false; };
  }, [path, knownFps]);
  const report = useRef(onPosition); report.current = onPosition;
  const moved = (v: HTMLVideoElement) => { if (fps > 0) setFrame(frameAt(v.currentTime, fps)); report.current?.(v.currentTime, fps); };
  const step = (frames: number) => { const v = video.current; if (v && stepVideoElement(v, frames, fps)) moved(v); };
  useFrameStepKeys(root, fps > 0, step);
  return <div ref={root} className="web-frame-video" data-web-frame-video>
    <video {...attrs} ref={video} key={path} src={src} controls preload="metadata" aria-label={label}
      onTimeUpdate={e => { moved(e.currentTarget); attrs?.onTimeUpdate?.(e); }}
      onSeeked={e => { moved(e.currentTarget); attrs?.onSeeked?.(e); }}/>
    <div className="native-video-controls web-frame-video-controls">
      <FrameStepButtons enabled={fps > 0} onStep={step}/>
      {fps > 0 && <span className="native-video-frame" data-frame-counter>{t('studio.video.frame', { frame: String(frame + 1) })}</span>}
    </div>
  </div>;
}
