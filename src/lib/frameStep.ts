import { useEffect, useRef, type RefObject } from 'react';

/** Largest frame step one call may ask for (mirrors native `video::MAX_STEP_FRAMES`). */
export const MAX_STEP_FRAMES = 600;

/** The frame-step keys (owner decision, PLAN L-07): `,` / `.` and Shift+←/→ only. Returns -1, 1 or 0. */
export function frameStepKey(e: Pick<KeyboardEvent, 'key' | 'shiftKey' | 'ctrlKey' | 'altKey' | 'metaKey'>): -1 | 0 | 1 {
  if (e.ctrlKey || e.altKey || e.metaKey) return 0;
  if (e.key === ',' && !e.shiftKey) return -1;
  if (e.key === '.' && !e.shiftKey) return 1;
  if (e.shiftKey && e.key === 'ArrowLeft') return -1;
  if (e.shiftKey && e.key === 'ArrowRight') return 1;
  return 0;
}

/** Text entry keeps its keys: `,`/`.` and Shift+arrows are typing/selection there. */
export function typingTarget(target: EventTarget | null): boolean {
  const el = target as Element | null;
  if (!el || typeof el.closest !== 'function') return false;
  if (el.closest('textarea, [contenteditable=""], [contenteditable="true"], select')) return true;
  const input = el.closest('input');
  return !!input && !['button', 'checkbox', 'radio', 'range', 'color', 'file', 'image', 'reset', 'submit'].includes(input.type);
}

/** Frames per second from a rational rate, or 0 when unknown/invalid. */
export function rateOf(numerator: number, denominator: number): number {
  const fps = numerator / denominator;
  return Number.isFinite(fps) && fps > 0 ? fps : 0;
}

/** Zero-based frame shown at `seconds` (the frame whose interval contains it). */
export function frameAt(seconds: number, fps: number): number {
  return fps > 0 && Number.isFinite(seconds) ? Math.max(0, Math.floor(seconds * fps + 1e-6)) : 0;
}

/**
 * Web `<video>` fallback (Windows WebView2, browser): pause and move by whole frames. Lands in the middle of the
 * target frame so rounding of the media clock cannot show its neighbour.
 */
export function stepVideoElement(video: HTMLVideoElement, frames: number, fps: number): boolean {
  if (!(fps > 0) || !frames || Math.abs(frames) > MAX_STEP_FRAMES) return false;
  video.pause();
  const duration = Number.isFinite(video.duration) ? video.duration : Infinity;
  const target = frameAt(video.currentTime, fps) + frames;
  const last = Number.isFinite(duration) ? Math.max(0, Math.ceil(duration * fps) - 1) : Infinity;
  const frame = Math.max(0, Math.min(last, target));
  video.currentTime = Math.min(duration, (frame + 0.5) / fps);
  return true;
}

/**
 * Cut points from the frame on screen (genvault's half-frame rule). A frame `f` starts at `f/fps`; a cut that keeps frames
 * with `start <= pts < end` keeps `f` as the first frame with `start = (f-0.5)/fps` and as the last with
 * `end = (f+0.5)/fps`, half a frame away from every frame boundary so rounding cannot flip it.
 */
export function cutAround(seconds: number, fps: number): { start: number; end: number } {
  const frame = frameAt(seconds, fps);
  return { start: Math.max(0, (frame - 0.5) / fps), end: (frame + 0.5) / fps };
}

type Stepper = { root: RefObject<HTMLElement | null>; step: (frames: number) => void; touched: number };
const steppers = new Set<Stepper>();
let clock = 0;
let listening = false;

const shown = (el: HTMLElement) => el.isConnected && !el.closest('[hidden]') && el.getClientRects().length > 0;
/** A modal that does not contain the player owns the keyboard. */
const blockedByModal = (el: HTMLElement) =>
  Array.from(document.querySelectorAll('dialog[open], [aria-modal="true"]')).some(modal => !modal.contains(el));

function onKey(e: KeyboardEvent) {
  if (e.defaultPrevented) return;
  const frames = frameStepKey(e);
  if (!frames || typingTarget(e.target)) return;
  const candidates = [...steppers].filter(s => s.root.current && shown(s.root.current) && !blockedByModal(s.root.current));
  if (!candidates.length) return;
  // The player holding focus wins; otherwise the one used (or mounted) last.
  const active = document.activeElement;
  const chosen = candidates.find(s => active && s.root.current!.contains(active))
    ?? candidates.reduce((a, b) => (b.touched > a.touched ? b : a));
  e.preventDefault();
  chosen.step(frames);
}

/**
 * Registers one player for the shared frame-step keys. Only one player reacts per key press: the focused one, else the
 * one clicked or mounted last. Text fields, hidden hosts and foreign modals keep their keys.
 */
export function useFrameStepKeys(root: RefObject<HTMLElement | null>, enabled: boolean, step: (frames: number) => void) {
  const latest = useRef(step);
  latest.current = step;
  useEffect(() => {
    if (!enabled) return;
    const entry: Stepper = { root, step: frames => latest.current(frames), touched: ++clock };
    steppers.add(entry);
    if (!listening) { window.addEventListener('keydown', onKey); listening = true; }
    const el = root.current;
    const touch = () => { entry.touched = ++clock; };
    el?.addEventListener('pointerdown', touch);
    return () => {
      el?.removeEventListener('pointerdown', touch);
      steppers.delete(entry);
      if (!steppers.size && listening) { window.removeEventListener('keydown', onKey); listening = false; }
    };
  }, [enabled, root]);
}
