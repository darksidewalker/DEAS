import { useEffect, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { NativeVideo, nativeVideo, type NativeVideoControl, type NativeVideoStatus } from '../studio/NativeVideo';

const BUCKETS = 160;
const clock = (s: number) => `${Math.floor(Math.max(0, s) / 60)}:${String(Math.floor(Math.max(0, s) % 60)).padStart(2, '0')}`;

/** A music player: the native audio surface plus a waveform whose played part fills like a real player.
 *  Peaks come from the native decoder; without them (or in the browser) it falls back to the plain controls. */
export function MusicPlayer({ path, name }: { path: string; name: string }) {
  const { t } = useI18n();
  const control = useRef<NativeVideoControl>(null);
  const [status, setStatus] = useState<NativeVideoStatus | null>(null);
  const [peaks, setPeaks] = useState<number[] | null>(null);
  useEffect(() => {
    setPeaks(null);
    if (!isTauri()) return;
    let alive = true;
    void invoke<number[]>('native_media_audio_peaks', { path, buckets: BUCKETS })
      .then(p => { if (alive && p.length) setPeaks(p); }, () => {});
    return () => { alive = false; };
  }, [path]);
  const duration = status?.duration && Number.isFinite(status.duration) ? status.duration : 0;
  const progress = duration ? Math.min(1, (status?.position ?? 0) / duration) : 0;
  const seek = (event: React.MouseEvent<HTMLDivElement>) => {
    if (!duration) return;
    const box = event.currentTarget.getBoundingClientRect();
    control.current?.seek(((event.clientX - box.left) / box.width) * duration);
  };
  const bars = peaks ?? Array.from({ length: 48 }, () => 0.12);
  // The played overlay is clipped at a fixed pixel width, so its bars never move or squeeze.
  const [width, setWidth] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const measure = () => setWidth(el.clientWidth);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return <div className="music-player" data-music-player>
    <div ref={box} className="music-waveform" data-waveform={name} onClick={seek} title={t('media.music.seek')}>
      <div className="music-waveform-bars" aria-hidden="true">{bars.map((p, i) => <span key={i} style={{ height: `${Math.max(6, p * 100)}%` }} />)}</div>
      {width > 0 && <div className="music-waveform-played" aria-hidden="true" style={{ width: `${progress * width}px` }}>
        <div className="music-waveform-bars" style={{ width: `${width}px` }}>{bars.map((p, i) => <span key={i} style={{ height: `${Math.max(6, p * 100)}%` }} />)}</div>
      </div>}
    </div>
    <p className="music-time" aria-hidden="true">{clock(status?.position ?? 0)} / {clock(duration)}</p>
    {nativeVideo()
      ? <NativeVideo source={{ path }} label={name} active audioOnly controlRef={control} onStatus={setStatus} />
      : <audio key={path} src={path} controls onTimeUpdate={e => setStatus(s => ({ ...(s ?? { position: 0, duration: 0, width: 0, height: 0, paused: true, muted: false, volume: 100 }), position: e.currentTarget.currentTime, duration: e.currentTarget.duration || duration }))} />}
  </div>;
}
