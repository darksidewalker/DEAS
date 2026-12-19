import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import './reference-media.css';

type Props = {
  path: string | undefined;
  name: string;
  duration: number | null;
  start: number;
  end: number;
  onChange: (patch: { trimStart: number; trimEnd: number }) => void;
  /** Frames per second: Shift+arrow then moves the window by exactly one frame instead of 0.1 s (PLAN L-07 F2). */
  fps?: number;
};

const STRIP_THUMBS = 8;
const MOVE_STEP = 0.5;
const MOVE_STEP_FINE = 0.1;

/**
 * Whole-crop move strip (V-06): thumbnails of the source with the crop window drawn over it.
 * Dragging the window (or its arrow keys) moves BOTH ends together, atomically, preserving the
 * span; the move is clamped to [-start, 3600-end] (3600 is the safety bound, not the source
 * duration) and needs two finite endpoints. These are trim nudges, not Director playhead keys.
 */
export function TrimStrip({ path, name, duration, start, end, onChange, fps }: Props) {
  const { t } = useI18n();
  const known = duration !== null && Number.isFinite(duration) && duration > 0;
  const movable = known && Number.isFinite(start) && Number.isFinite(end) && end > start;
  const [thumbs, setThumbs] = useState<string[]>([]);
  const strip = useRef<HTMLDivElement | null>(null);
  const drag = useRef<{ x: number; start: number; end: number } | null>(null);
  useEffect(() => {
    setThumbs([]);
    if (!known || !isTauri() || !path) return;
    let alive = true;
    const count = Math.max(4, Math.min(STRIP_THUMBS, Math.floor(duration / 0.5) || 4));
    void Promise.all(Array.from({ length: count }, (_, i) => {
      const seconds = ((i + 0.5) * duration) / count;
      return invoke<string>('native_media_reference_thumbnail', { path, seconds }).then(convertFileSrc, () => '');
    })).then(frames => { if (alive) setThumbs(frames); });
    return () => { alive = false; };
  }, [path, duration, known]);
  const move = (delta: number) => {
    if (!movable) return;
    // Clamp so the window stays inside [0, 3600]; the span itself never changes.
    const clamped = Math.max(-start, Math.min(3600 - end, delta));
    const nextStart = start + clamped;
    const nextEnd = end + clamped;
    if (nextStart !== start || nextEnd !== end) onChange({ trimStart: nextStart, trimEnd: nextEnd });
  };
  const onPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!movable) return;
    drag.current = { x: e.clientX, start, end };
    if (e.pointerId !== undefined) e.currentTarget.setPointerCapture?.(e.pointerId);
  };
  const onPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const anchor = drag.current;
    const box = strip.current?.getBoundingClientRect();
    if (!anchor || !box || box.width <= 0 || !known) return;
    move(((e.clientX - anchor.x) / box.width) * duration);
  };
  const onPointerUp = () => { drag.current = null; };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!movable) return;
    const step = e.shiftKey ? (fps && fps > 0 ? 1 / fps : MOVE_STEP_FINE) : MOVE_STEP;
    if (e.key === 'ArrowLeft') { e.preventDefault(); move(-step); }
    else if (e.key === 'ArrowRight') { e.preventDefault(); move(step); }
  };
  if (!known) return null;
  const left = `${(Math.max(0, start) / duration) * 100}%`;
  const width = `${((Math.min(end, duration) - Math.max(0, start)) / duration) * 100}%`;
  return (
    <div
      ref={strip}
      className={`reference-media-strip${movable ? '' : ' disabled'}`}
      role="slider"
      tabIndex={movable ? 0 : -1}
      aria-label={t('studio.run.video.trimStripMove', { name })}
      aria-valuemin={0}
      aria-valuemax={3600}
      aria-valuenow={movable ? Math.min(3600, Math.max(0, start)) : 0}
      aria-valuetext={movable ? t('studio.run.video.preview.selection', { start: start.toFixed(2), end: end.toFixed(2), seconds: (end - start).toFixed(2) }) : ''}
      data-trim-strip={name}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onKeyDown={onKeyDown}
      title={t('studio.run.video.trimStripMove', { name })}
    >
      <div className="reference-media-strip-track" aria-hidden="true">
        {thumbs.map((thumb, i) => thumb
          ? <img key={i} src={thumb} alt="" draggable={false} />
          : <span key={i} className="reference-media-strip-slot" aria-hidden="true" />)}
      </div>
      <div className="reference-media-strip-window" style={{ left, width }} aria-hidden="true" />
    </div>
  );
}
