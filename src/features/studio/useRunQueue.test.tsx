import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { pollWorkbench, readCurrentWorkbench, type JobStatus, type WorkbenchSnapshot } from '../../lib/jobs';
import { WORKBENCH_ADMITTED } from '../../lib/workbenchEvents';
import { useQueueObserver, useRunQueue } from './useRunQueue';

vi.mock('../../lib/jobs', () => ({ pollWorkbench: vi.fn(), readCurrentWorkbench: vi.fn() }));

const job = (id: string, state: JobStatus['state']) => ({ id, state, outputs: [], baseUrl: 'http://b/' }) as unknown as JobStatus;
const snapshot = (jobs: JobStatus[], over: Partial<WorkbenchSnapshot> = {}): WorkbenchSnapshot => ({ jobs, preparing: 0, capacity: 1, stopAvailable: true, admissionEpoch: 1, stopping: false, ...over });
beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.resetAllMocks(); });

const mount = () => {
  const setError = vi.fn(), onRecovered = vi.fn(), onSucceeded = vi.fn(), onPlanStepDone = vi.fn();
  const view = renderHook(() => {
    const queue = useRunQueue({ native: true, scanning: false, setError });
    useQueueObserver(queue, { native: true, samBusy: false, media: null, setError, onRecovered, onSucceeded, onPlanStepDone });
    return queue;
  });
  return { ...view, queue: () => view.result.current, setError, onRecovered, onSucceeded, onPlanStepDone };
};
/** Mounts with the first native read done, so Run is admitted. */
const ready = async (jobs: JobStatus[] = []) => {
  vi.mocked(readCurrentWorkbench).mockResolvedValueOnce(snapshot(jobs));
  const m = mount();
  expect(m.queue().admissionBlocked).toBe(true);
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  return m;
};
const tick = () => act(async () => { await vi.advanceTimersByTimeAsync(1000); });

it('admits Run only after the native queue was read, then goes quiet, and shows the newest job first', async () => {
  const m = await ready([job('old', 'succeeded'), job('new', 'succeeded')]);
  expect(m.queue().jobs.map(j => j.id)).toEqual(['new', 'old']);
  expect([m.queue().admissionBlocked, m.queue().serialBlocked]).toEqual([false, false]);
  expect(m.onRecovered).toHaveBeenCalledTimes(1);
  await tick(); await tick();
  expect(pollWorkbench).not.toHaveBeenCalled(); expect(readCurrentWorkbench).toHaveBeenCalledTimes(1);
});

it('two overlapping preparations stay busy until the last one ends, and an admitted one asks for a fresh read', async () => {
  const m = await ready();
  vi.mocked(readCurrentWorkbench).mockResolvedValue(snapshot([job('a', 'succeeded')]));
  let first!: ReturnType<ReturnType<typeof m.queue>['beginRun']>, second!: typeof first;
  act(() => { first = m.queue().beginRun(); second = m.queue().beginRun(); });
  expect([m.queue().working, m.queue().lock.current]).toEqual([true, true]);
  act(() => m.queue().finishRun(first, false));
  expect([m.queue().working, m.queue().lock.current]).toEqual([true, true]);
  act(() => m.queue().finishRun(second, true));
  expect([m.queue().working, m.queue().lock.current, m.queue().admissionBlocked]).toEqual([false, false, true]);
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(m.queue().admissionBlocked).toBe(false);
});

it('Stop voids tickets and ends the planned step; a late reply of the old run cannot unlock or count twice', async () => {
  const m = await ready();
  let ticket!: ReturnType<ReturnType<typeof m.queue>['beginRun']>;
  act(() => { ticket = m.queue().beginRun(); m.queue().planRun.current = { jobId: 'a', index: 0, all: true, ltx: false }; m.queue().setAutoPlan(true); });
  act(() => m.queue().beginStop());
  expect(m.queue().activeRun(ticket)).toBe(false);
  expect([m.queue().working, m.queue().stopping, m.queue().autoPlan, m.queue().planRun.current, m.queue().admissionBlocked]).toEqual([false, true, false, null, true]);
  act(() => m.queue().endStop());
  let next!: typeof ticket; act(() => { next = m.queue().beginRun(); });
  act(() => m.queue().finishRun(ticket, true)); // belongs to the stopped generation
  expect([m.queue().working, m.queue().activeRun(next)]).toEqual([true, true]);
});

it('a reply that was already on its way when Stop was pressed is dropped', async () => {
  const m = await ready([job('a', 'running')]);
  let answer!: (s: WorkbenchSnapshot) => void;
  vi.mocked(pollWorkbench).mockImplementationOnce(() => new Promise(done => { answer = done; }));
  await tick();
  act(() => { m.queue().beginStop(); m.queue().adoptSnapshot(snapshot([job('a', 'cancelled')], { admissionEpoch: 2 })); });
  await act(async () => { answer(snapshot([job('a', 'running')])); await vi.advanceTimersByTimeAsync(0); });
  expect(m.queue().jobs[0].state).toBe('cancelled');
});

it('an unknown job holds the queue until the user stopped it', async () => {
  const m = await ready();
  act(() => m.queue().addJob(job('u', 'unknown')));
  expect(m.queue().current?.id).toBe('u'); expect(m.queue().serialBlocked).toBe(true);
  act(() => { m.queue().stopped.current.add('u'); m.queue().setStopStatus('stopped'); });
  expect(m.queue().current).toBeUndefined(); expect(m.queue().serialBlocked).toBe(false);
});

it('the planned step is reported once it succeeds, survives an unknown state and ends the plan when it fails', async () => {
  const m = await ready([job('p', 'running')]);
  act(() => { m.queue().planRun.current = { jobId: 'p', index: 0, all: true, ltx: false }; m.queue().setAutoPlan(true); });
  vi.mocked(pollWorkbench).mockResolvedValueOnce(snapshot([job('p', 'unknown')]));
  await tick();
  expect(m.queue().planRun.current?.jobId).toBe('p'); expect(m.queue().autoPlan).toBe(true);
  vi.mocked(pollWorkbench).mockResolvedValueOnce(snapshot([job('p', 'succeeded')]));
  await tick();
  expect(m.onPlanStepDone).toHaveBeenCalledWith(expect.objectContaining({ id: 'p' })); expect(m.onSucceeded).toHaveBeenCalledTimes(1);
  act(() => { m.queue().planRun.current = { jobId: 'q', index: 1, all: true, ltx: false }; m.queue().addJob(job('q', 'running')); });
  vi.mocked(pollWorkbench).mockResolvedValueOnce(snapshot([job('p', 'succeeded'), job('q', 'failed')]));
  await tick();
  expect([m.queue().planRun.current, m.queue().autoPlan]).toEqual([null, false]); expect(m.onSucceeded).toHaveBeenCalledTimes(1);
});

it('a job admitted from another tab wakes the idle queue; a read error is shown and retried', async () => {
  const m = await ready();
  vi.mocked(pollWorkbench).mockRejectedValueOnce(new Error('offline')).mockResolvedValue(snapshot([job('t', 'running')]));
  act(() => { window.dispatchEvent(new Event(WORKBENCH_ADMITTED)); });
  await tick(); expect(m.setError).toHaveBeenCalledWith('offline');
  await tick(); expect(m.queue().jobs.map(j => j.id)).toEqual(['t']);
});
