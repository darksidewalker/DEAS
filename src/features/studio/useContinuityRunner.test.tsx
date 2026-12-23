import { act, cleanup, renderHook } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { ContinuityPlan } from '../../lib/continuity';
import { readH3Session, readLtxSession, type JobStatus } from '../../lib/jobs';
import { useContinuityRunner, type PlanStepHost } from './useContinuityRunner';
import { useMovieChain } from './useMovieChain';
import { useRunQueue } from './useRunQueue';

vi.mock('../../lib/jobs', () => ({ readH3Session: vi.fn(), readLtxSession: vi.fn(), pollWorkbench: vi.fn(), readCurrentWorkbench: vi.fn() }));

afterEach(() => { cleanup(); vi.resetAllMocks(); });

const t = (key: string) => key;
const plan: ContinuityPlan = { enabled: true, session: 'mine', outputMode: 'segment', steps: [{ id: 's1', seconds: 5, action: 'a' }, { id: 's2', seconds: 4, action: 'b' }] };
const job = (id: string) => ({ id, state: 'succeeded', baseUrl: 'http://b/' }) as unknown as JobStatus;
const clips = (...list: [string, string | null][]) => ({ latestId: null, clips: list.map(([clipId, parent], i) => ({ clipId, parent, completed: i + 1, modeFamily: 'fl2va' })) }) as never;

beforeEach(() => { vi.mocked(readH3Session).mockResolvedValue(clips(['take1', null])); });

/** Run all and the runner over a real queue and movie chain; `host` overrides what Studio would pass. */
const mount = (host: Partial<PlanStepHost> = {}, on = true) => {
  const run = vi.fn<PlanStepHost['run']>().mockResolvedValue({}), setError = vi.fn(), report = vi.fn();
  const view = renderHook(() => {
    const queue = useRunQueue({ native: false, scanning: false, setError });
    const movie = useMovieChain(queue, { t, onWizardApplied: report });
    const [user, setUser] = useState(plan);
    const active = movie.moviePlan?.plan ?? user;
    const runner = useContinuityRunner(queue, movie,
      { plan: active, on, planOf: () => active, setPlanOf: (_, v) => { if (movie.moviePlan) movie.updatePlan(v); else setUser(v); } },
      { run, samBusy: false, wildcards: { pending: false, error: '' }, unready: false, forgetError: () => {}, startError: () => 'not started', setError, t, ...host });
    return { queue, movie, runner, user };
  });
  const get = () => view.result.current;
  // Nothing in flight: the queue has read the native side once.
  act(() => get().queue.setRecovered(true));
  return { get, run, setError, report };
};
/** Step 1's job is registered as the running plan step, as Studio's Run does it. */
const submitted = (m: ReturnType<typeof mount>, all: boolean, ltx = false) => act(() => { m.get().queue.planRun.current = { jobId: 'j1', index: 0, all, ltx }; if (all) m.get().queue.setAutoPlan(true); });

it('pins the clip of the finished step into the plan and only then lets Run all start the next one', async () => {
  const m = mount();
  submitted(m, true);
  expect(m.run).not.toHaveBeenCalled(); // the running step holds Run all back
  await act(() => m.get().runner.pinClip(job('j1')));
  expect(m.get().user.steps[0]).toMatchObject({ clipId: 'take1', jobId: 'j1', modeFamily: 'fl2va' });
  expect(readH3Session).toHaveBeenCalledWith('http://b/', 'mine');
  expect([m.get().queue.planRun.current, m.get().queue.resolving]).toEqual([null, false]);
  expect(m.run.mock.calls).toEqual([[{ index: 1, all: true }]]);
});

it('reads the LTX session for an LTX step, and ignores a job that is not the running step', async () => {
  vi.mocked(readLtxSession).mockResolvedValue(clips(['ltx1', null]));
  const m = mount();
  submitted(m, false, true);
  await act(() => m.get().runner.pinClip(job('other')));
  expect([m.get().queue.planRun.current?.jobId, vi.mocked(readLtxSession).mock.calls.length]).toEqual(['j1', 0]);
  await act(() => m.get().runner.pinClip(job('j1')));
  expect(m.get().user.steps[0].clipId).toBe('ltx1');
  expect(readH3Session).not.toHaveBeenCalled();
  expect(m.run).not.toHaveBeenCalled(); // a single step, not Run all
});

it('drops the session reply that arrives after Stop', async () => {
  let reply!: (value: never) => void;
  vi.mocked(readH3Session).mockReturnValue(new Promise(resolve => { reply = resolve; }));
  const m = mount();
  submitted(m, true);
  let pinned!: Promise<void>;
  act(() => { pinned = m.get().runner.pinClip(job('j1')); });
  expect(m.get().queue.resolving).toBe(true);
  act(() => m.get().queue.beginStop());
  await act(async () => { reply(clips(['take1', null])); await pinned; });
  expect(m.get().user).toBe(plan);
  expect([m.setError.mock.calls.at(-1), m.run.mock.calls.length]).toEqual([[''], 0]);
});

it('ends Run all when the step left no clip, and tells the movie chain which shot cannot follow', async () => {
  vi.mocked(readH3Session).mockResolvedValue(clips());
  const m = mount();
  act(() => { m.get().movie.hold(3, { plan, shotIds: ['seg-1', 'seg-2'] }); });
  act(() => { m.get().movie.start(3, ['seg-1', 'seg-2']); m.get().queue.planRun.current = { jobId: 'j1', index: 0, all: true, ltx: false, movie: 3 }; });
  m.run.mockClear();
  await act(() => m.get().runner.pinClip(job('j1')));
  expect(m.setError).toHaveBeenLastCalledWith('studio.run.cont.noClip');
  expect([m.get().queue.autoPlan, m.get().movie.owns(3), m.run.mock.calls.length]).toEqual([false, false, 0]);
  expect(m.get().movie.observed.abortNotice).toMatchObject({ n: 3, index: 1, shotId: 'seg-2', error: 'studio.run.cont.noClip' });
});

it('aborts the movie chain with the reason when Run refuses its step', async () => {
  const forgetError = vi.fn(), m = mount({ forgetError });
  m.run.mockResolvedValue(undefined);
  act(() => { m.get().movie.hold(4, { plan, shotIds: ['seg-1', 'seg-2'] }); });
  await act(async () => { m.get().movie.start(4, ['seg-1', 'seg-2']); });
  expect(m.run.mock.calls).toEqual([[{ index: 0, all: true }]]);
  expect(forgetError).toHaveBeenCalledOnce();
  expect([m.get().queue.autoPlan, m.get().movie.owns(4)]).toEqual([false, false]);
  expect(m.get().movie.observed.abortNotice).toMatchObject({ n: 4, index: 0, error: 'not started' });
});

it('ends the movie chain with the wildcard error, but lets a chain with every shot made just finish', async () => {
 const wildcards = { pending: false, error: 'bad wildcard' };
 for (const [steps, notice] of [[plan.steps, { n: 5, index: 0, shotId: 'seg-1', error: 'bad wildcard' }], [plan.steps.map(s => ({ ...s, clipId: s.id })), null]] as const) {
  const m = mount({ wildcards });
  act(() => { m.get().movie.hold(5, { plan: { ...plan, steps: [...steps] }, shotIds: ['seg-1', 'seg-2'] }); });
  await act(async () => { m.get().movie.start(5, ['seg-1', 'seg-2']); });
  expect([m.get().queue.autoPlan, m.get().movie.owns(5), m.run.mock.calls.length]).toEqual([false, false, 0]);
  if (notice) expect(m.get().movie.observed.abortNotice).toMatchObject(notice); else expect(m.get().movie.observed.abortNotice).toBeNull();
 }
});

it('starts a step by hand only when Studio is ready and the plan is on', () => {
  for (const [host, on] of [[{ unready: true }, true], [{ wildcards: { pending: true, error: '' } }, true], [{}, false]] as const) {
    const held = mount(host, on);
    act(() => held.get().runner.runPlan(false));
    act(() => held.get().runner.runPlan(true));
    expect([held.run.mock.calls.length, held.get().queue.autoPlan]).toEqual([0, false]);
  }
  const m = mount();
  act(() => m.get().runner.runPlan(false));
  expect(m.run.mock.calls).toEqual([[{ index: 0, all: false }]]);
});
