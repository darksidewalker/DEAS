import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import type { JobStatus } from '../../lib/jobs';
import type { VideoIntentV1 } from '../../lib/videoIntent';
import type { WizardRun } from '../../lib/wizards';
import { useMovieChain, useMovieChainObserver } from './useMovieChain';
import { useRunQueue } from './useRunQueue';

afterEach(cleanup);

const job = (id: string, state: JobStatus['state'], clip?: string) => ({ id, state, baseUrl: 'http://b/', outputRoot: '/out',
  outputs: clip ? [{ filename: clip, subfolder: 'video', type: 'output', format: 'video/h264-mp4' }] : [] }) as unknown as JobStatus;
const intent = { width: 1216, height: 672, seed: 7, model: 'h3.safetensors' } as unknown as VideoIntentV1;
const continuity = { shotIds: ['seg-1', 'seg-2', 'seg-3'], plan: { enabled: true, session: 'mm', outputMode: 'segment' as const, steps: [{ id: 'seg-1', seconds: 5, action: 'a' }] } };
const t = (key: string) => key;

const mount = () => {
  const report = vi.fn<(n: number, error?: string, run?: WizardRun) => void>();
  const view = renderHook(() => {
    const queue = useRunQueue({ native: false, scanning: false, setError: () => {} });
    const movie = useMovieChain(queue, { t, onWizardApplied: report });
    useMovieChainObserver(queue, movie, { t, onWizardApplied: report });
    return { queue, movie };
  });
  const get = () => view.result.current;
  /** `state shot` of every report so far, in order. */
  const reports = () => report.mock.calls.map(c => `${c[2]?.state} ${c[2]?.step?.shotId}`);
  return { get, report, reports };
};
/** A held, running chain whose first shot's job is submitted and running. */
const running = () => {
  const m = mount();
  act(() => { m.get().movie.hold(9, continuity); });
  act(() => { m.get().movie.start(9, continuity.shotIds); });
  act(() => { const first = job('j1', 'running'); m.get().queue.addJob(first); m.get().movie.trackShot(first, intent, 0); });
  return m;
};

it('a hand-over holds its own copy of the plan, starts the chain and reports each shot with its clip', () => {
  const m = running();
  expect(m.get().movie.moviePlan?.plan).toEqual(continuity.plan);
  expect(m.get().movie.moviePlan?.plan).not.toBe(continuity.plan);
  expect(m.get().movie.activeChain()?.n).toBe(9);
  expect(m.get().queue.autoPlan).toBe(true);
  expect(m.reports()).toEqual(['queued seg-1', 'running seg-1']);
  act(() => m.get().queue.setJobs([job('j1', 'succeeded', 'one.mp4')]));
  expect(m.report).toHaveBeenLastCalledWith(9, undefined, expect.objectContaining({ state: 'succeeded', step: { index: 0, shotId: 'seg-1', total: 3 },
    picture: { path: '/out/video/one.mp4', width: 1216, height: 672, seed: 7, checkpoint: 'h3.safetensors', video: true } }));
  act(() => m.get().movie.updatePlan(p => ({ ...p, session: 'next' })));
  expect(m.get().movie.moviePlan?.plan.session).toBe('next');
  act(() => m.get().movie.release());
  expect([m.get().movie.moviePlan, m.get().movie.owns(9), m.get().movie.activeChain()]).toEqual([null, false, null]);
});

it('an abort delivers the finished clip first and then exactly one terminal notice', () => {
  const m = running();
  // The clip's success and the reason the chain cannot go on land in the same commit.
  act(() => {
    m.get().queue.setJobs([job('j1', 'succeeded', 'one.mp4')]);
    m.get().movie.abort(9, 1, continuity.shotIds, 'no clip');
    m.get().movie.abort(9, 2, continuity.shotIds, 'again');
  });
  expect(m.reports()).toEqual(['queued seg-1', 'running seg-1', 'succeeded seg-1', 'unknown seg-2']);
  expect(m.report).toHaveBeenLastCalledWith(9, undefined, { state: 'unknown', error: 'no clip', step: { index: 1, shotId: 'seg-2', total: 3 } });
  act(() => m.get().queue.setJobs([job('j1', 'succeeded', 'one.mp4')]));
  expect(m.report).toHaveBeenCalledTimes(4);
});

it('a notice waits for a shot job that has not settled, and a new hand-over drops a notice not yet sent', () => {
  const m = running();
  act(() => m.get().movie.abort(9, 1, continuity.shotIds, 'no clip'));
  expect(m.reports()).toEqual(['queued seg-1', 'running seg-1']);
  act(() => m.get().movie.reset());
  act(() => m.get().queue.setJobs([job('j1', 'succeeded', 'one.mp4')]));
  expect(m.reports()).toEqual(['queued seg-1', 'running seg-1', 'succeeded seg-1']);
});

it('Stop on a chain whose shot is still in the native reply marks it: clip first, then one cancelled notice for the next shot', () => {
  const m = running();
  act(() => { const settle = m.get().movie.stopAll(); settle([job('j1', 'succeeded', 'one.mp4')]); });
  expect(m.reports()).toEqual(['queued seg-1', 'running seg-1']);
  act(() => m.get().queue.setJobs([job('j1', 'succeeded', 'one.mp4')]));
  expect(m.reports()).toEqual(['queued seg-1', 'running seg-1', 'succeeded seg-1', 'unknown seg-2']);
  expect(m.report).toHaveBeenLastCalledWith(9, undefined, expect.objectContaining({ error: 'wizards.run.cancelled' }));
});

it('a stopped shot job that ends cancelled gives only its own notice', () => {
  const m = running();
  act(() => { m.get().movie.stopAll()([job('j1', 'cancelled')]); });
  act(() => m.get().queue.setJobs([job('j1', 'cancelled')]));
  expect(m.reports()).toEqual(['queued seg-1', 'running seg-1', 'cancelled seg-1']);
});

it('Stop ends a chain whose shot job the native reply no longer lists, or that has none yet', () => {
  const gone = running();
  act(() => { gone.get().movie.stopAll()([]); });
  expect(gone.reports()).toEqual(['queued seg-1', 'running seg-1', 'unknown seg-1']);

  const idle = mount();
  act(() => { idle.get().movie.hold(9, continuity); idle.get().movie.start(9, continuity.shotIds); });
  act(() => { idle.get().movie.stopAll()([]); });
  expect(idle.reports()).toEqual(['queued seg-1', 'unknown seg-1']);
});

it('Stop on one shot job ends the planned step and the chain after that shot', () => {
  const m = running();
  act(() => { m.get().queue.planRun.current = { jobId: 'other', index: 0, all: true, ltx: false }; });
  act(() => m.get().movie.stopShot('j1'));
  expect([m.get().queue.planRun.current, m.get().queue.autoPlan]).toEqual([null, false]);
  act(() => m.get().queue.setJobs([job('j1', 'succeeded', 'one.mp4')]));
  expect(m.reports()).toEqual(['queued seg-1', 'running seg-1', 'succeeded seg-1', 'unknown seg-2']);
});

it('ordinary Studio Continuity is untouched: no held plan, no reports, and Stop on its job leaves the plan run alone', () => {
  const m = mount();
  const step = { jobId: 'u1', index: 0, all: true, ltx: false };
  act(() => { m.get().queue.planRun.current = step; m.get().queue.setAutoPlan(true); });
  act(() => {
    const mine = job('u1', 'running');
    m.get().queue.addJob(mine);
    m.get().movie.trackShot(mine, intent, 0);
    m.get().movie.updatePlan(p => ({ ...p, session: 'never' }));
    m.get().movie.stopShot('u1');
    m.get().movie.stopAll()([]);
  });
  act(() => m.get().queue.setJobs([job('u1', 'succeeded', 'u1.mp4')]));
  expect(m.report).not.toHaveBeenCalled();
  expect([m.get().movie.moviePlan, m.get().movie.activeChain(), m.get().queue.planRun.current, m.get().queue.autoPlan]).toEqual([null, null, step, true]);
});
