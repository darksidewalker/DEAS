import test from 'node:test';
import assert from 'node:assert/strict';
import { MAX_STEP_FRAMES, frameStepKey, rateOf, frameAt, cutAround, stepVideoElement } from '../src/lib/frameStep.ts';

/** Keyboard events are plain records here; only key and the modifier flags matter. */
const key = (k: string, over: { shiftKey?: boolean; ctrlKey?: boolean; altKey?: boolean; metaKey?: boolean } = {}) =>
  ({ key: k, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, ...over });

/** A <video>-shaped fake: stepVideoElement only reads currentTime/duration and calls pause(). */
const fakeVideo = (currentTime: number, duration: number) =>
  ({ currentTime, duration, paused: false, pause() { this.paused = true; } }) as unknown as HTMLVideoElement;

test('MAX_STEP_FRAMES is the shared native bound', () => {
  assert.equal(MAX_STEP_FRAMES, 600);
});

test('frameStepKey steps only on , and . without shift and on Shift+arrows', () => {
  assert.equal(frameStepKey(key(',')), -1);
  assert.equal(frameStepKey(key('.')), 1);
  assert.equal(frameStepKey(key(',', { shiftKey: true })), 0);
  assert.equal(frameStepKey(key('.', { shiftKey: true })), 0);
  assert.equal(frameStepKey(key('ArrowLeft', { shiftKey: true })), -1);
  assert.equal(frameStepKey(key('ArrowRight', { shiftKey: true })), 1);
  // Unshifted arrows and other keys never step.
  assert.equal(frameStepKey(key('ArrowLeft')), 0);
  assert.equal(frameStepKey(key('ArrowRight')), 0);
  assert.equal(frameStepKey(key('a')), 0);
  assert.equal(frameStepKey(key('Enter')), 0);
  assert.equal(frameStepKey(key(' ')), 0);
});

test('frameStepKey suppresses stepping under ctrl, alt or meta', () => {
  assert.equal(frameStepKey(key(',', { ctrlKey: true })), 0);
  assert.equal(frameStepKey(key('.', { ctrlKey: true })), 0);
  assert.equal(frameStepKey(key(',', { altKey: true })), 0);
  assert.equal(frameStepKey(key('.', { metaKey: true })), 0);
  assert.equal(frameStepKey(key('ArrowLeft', { shiftKey: true, ctrlKey: true })), 0);
  assert.equal(frameStepKey(key('ArrowRight', { shiftKey: true, altKey: true })), 0);
});

test('rateOf passes valid rational rates through and maps invalid ones to 0', () => {
  assert.equal(rateOf(24, 1), 24);
  assert.equal(rateOf(24000, 1001), 24000 / 1001);
  assert.equal(rateOf(30000, 1001), 30000 / 1001);
  assert.equal(rateOf(24, 0), 0);
  assert.equal(rateOf(0, 24), 0);
  assert.equal(rateOf(Number.NaN, 24), 0);
  assert.equal(rateOf(24, Number.NaN), 0);
  assert.equal(rateOf(-24, 24), 0);
  assert.equal(rateOf(24, -24), 0);
  assert.equal(rateOf(Number.POSITIVE_INFINITY, 24), 0);
});

test('frameAt floors seconds*fps with an epsilon and clamps at the first frame', () => {
  assert.equal(frameAt(0, 24), 0);
  assert.equal(frameAt(1, 24), 24);
  assert.equal(frameAt(0.5, 24), 12);
  assert.equal(frameAt(2 / 24, 24), 2);
  // Binary rounding of 0.3*10 and 0.7*10 falls just below the integer; the epsilon must lift it.
  assert.equal(frameAt(0.3, 10), 3);
  assert.equal(frameAt(0.7, 10), 7);
  assert.equal(frameAt(-0.5, 24), 0);
  assert.equal(frameAt(1, 0), 0);
  assert.equal(frameAt(1, -24), 0);
  assert.equal(frameAt(Number.NaN, 24), 0);
});

test('cutAround keeps the shown frame with half-frame slack on both sides', () => {
  const shown = cutAround(0.5, 24); // frame 12 at 24 fps
  assert.equal(shown.start, 11.5 / 24);
  assert.equal(shown.end, 12.5 / 24);
  assert.ok(shown.start < shown.end);
  // The frame boundary of the shown frame stays strictly inside the cut.
  assert.ok(shown.start < 12 / 24);
  assert.ok(shown.end > 12 / 24);
  const first = cutAround(0, 24); // frame 0: the start cannot go negative
  assert.equal(first.start, 0);
  assert.equal(first.end, 0.5 / 24);
  const one = cutAround(1, 24); // frame 24
  assert.equal(one.start, 23.5 / 24);
  assert.equal(one.end, 24.5 / 24);
});

test('stepVideoElement refuses invalid rates, zero and oversized steps without touching the video', () => {
  const refused: [number, number][] = [[1, 0], [1, -24], [0, 24], [601, 24], [-601, 24], [Number.NaN, 24]];
  for (const [frames, fps] of refused) {
    const video = fakeVideo(1, 2);
    assert.equal(stepVideoElement(video, frames, fps), false);
    assert.equal(video.paused, false);
    assert.equal(video.currentTime, 1);
  }
});

test('stepVideoElement pauses and lands in the middle of the target frame', () => {
  const forward = fakeVideo(1, 2);
  assert.equal(stepVideoElement(forward, 1, 24), true);
  assert.equal(forward.paused, true);
  assert.equal(forward.currentTime, 25.5 / 24); // frame 24 + 1 at 24 fps, mid-frame
  const back = fakeVideo(1, 2);
  assert.equal(stepVideoElement(back, -1, 24), true);
  assert.equal(back.paused, true);
  assert.equal(back.currentTime, 23.5 / 24);
});

test('stepVideoElement clamps to the first frame, the last frame and the duration', () => {
  const start = fakeVideo(0, 2);
  assert.equal(stepVideoElement(start, -5, 24), true);
  assert.equal(start.currentTime, 0.5 / 24); // never before the first frame
  const end = fakeVideo(1.9, 2);
  assert.equal(stepVideoElement(end, 100, 24), true);
  assert.equal(end.currentTime, 47.5 / 24); // ceil(2*24)-1 is the last frame
  const tail = fakeVideo(1, 2.1);
  assert.equal(stepVideoElement(tail, 50, 24), true);
  assert.equal(tail.currentTime, 2.1); // capped at the duration
});

test('stepVideoElement allows exactly MAX_STEP_FRAMES and trusts streams without a duration', () => {
  const edge = fakeVideo(0, 100);
  assert.equal(stepVideoElement(edge, MAX_STEP_FRAMES, 24), true);
  assert.equal(edge.currentTime, 600.5 / 24);
  const stream = fakeVideo(1, Number.POSITIVE_INFINITY);
  assert.equal(stepVideoElement(stream, MAX_STEP_FRAMES, 24), true);
  assert.equal(stream.currentTime, 624.5 / 24); // no last-frame bound while streaming
});