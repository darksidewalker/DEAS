import { useEffect, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import './reference-media.css';

const BUCKETS = 128;

type Props = {
  path: string | undefined;
  name: string;
  duration: number | null;
  start: number;
  end: number;
};

/**
 * Audio waveform under the crop strip (V-06 remainder). Peaks come from the
 * native command (mono 8 kHz decode, per-bucket max, normalized); a source
 * without audio answers an empty list and this renders nothing. The waveform
 * is decorative: the accessible trimming controls stay the numbers and the
 * crop strip.
 */
export function TrimWaveform({ path, name, duration, start, end }: Props) {
  const [peaks, setPeaks] = useState<number[] | null>(null);
  useEffect(() => {
    setPeaks(null);
    if (!isTauri() || !path || duration === null || !Number.isFinite(duration) || duration <= 0) return;
    let alive = true;
    void invoke<number[]>('native_media_audio_peaks', { path, buckets: BUCKETS })
      .then((p) => {
        if (alive) setPeaks(p.length > 0 ? p : null);
      })
      .catch(() => {
        if (alive) setPeaks(null);
      });
    return () => {
      alive = false;
    };
  }, [path, duration]);
  if (!peaks) return null;
  const span = duration ?? 1;
  const left = `${(Math.max(0, start) / span) * 100}%`;
  const width = `${((Math.min(end, span) - Math.max(0, start)) / span) * 100}%`;
  return (
    <div className="reference-media-waveform" aria-hidden="true" data-waveform={name}>
      <div className="reference-media-waveform-bars">
        {peaks.map((peak, index) => (
          <span key={index} style={{ height: `${Math.max(6, peak * 100)}%` }} />
        ))}
      </div>
      <div className="reference-media-strip-window" style={{ left, width }} />
    </div>
  );
}
