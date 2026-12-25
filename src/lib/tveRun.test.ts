import { describe, expect, it } from 'vitest';
import { runPlan, type ItemRun, type RunContext, type RunDeps, type RunSignal } from './tveRun';
import type { PlanItem, TveBuiltPlan } from './tvePlan';
import { UNKNOWN_READS, type JobStatus } from './jobs';
import type { FinishRequest, FinishStatus } from './tveFinish';
import { defaultVideoOutput, type VideoEnhanceIntentV1, type VideoPost } from './videoIntent';
import { defaultTve, type TvePref } from '../features/studio/TvePostControls';

const job = (id: string, state: JobStatus['state'], error: string | null = null): JobStatus => ({
  id, baseUrl: '', promptId: null, state, outputs: [], error, generationReady: false,
});

const finish = (patch: Partial<FinishStatus> & { id?: string } = {}): FinishStatus => ({
  id: 'fin-1', state: 'running', progress: 0, mode: 'encode', seconds: 10, path: null, error: null, ...patch,
});

const planItem = (key: string, patch: Partial<PlanItem> = {}): PlanItem => ({
  key, path: `/v/${key}.mp4`, name: key, cut: null,
  enhance: { ...defaultTve, denoise: true }, group: null, audio: true, exported: false, ...patch,
});

const infosFor = (entries: Record<string, { seconds: number; hasAudio: boolean }>): RunContext['infos'] => entries;

const makeCtx = (patch: Partial<RunContext> = {}): RunContext => ({
  output: defaultVideoOutput,
  videoPost: (p: TvePref): VideoPost | undefined => (p.denoise ? { rtx: { denoise: p.denoiseQuality } } : undefined),
  infos: {},
  quality: 'high',
  ...patch,
});

interface Fake {
  deps: RunDeps;
  calls: {
    inspect: string[];
    upload: string[];
    epoch: number;
    submit: { intent: VideoEnhanceIntentV1; epoch: number }[];
    poll: number;
    stopJob: JobStatus[];
    startFinish: FinishRequest[];
    finishStatus: number;
    cancelFinish: string[];
    wait: number[];
  };
  events: string[];
}

function fakeDeps(opts: {
  pollQueue?: JobStatus[][];
  finishQueue?: FinishStatus[];
  wait?: (ms: number) => void;
  startFinish?: (request: FinishRequest) => Promise<FinishStatus | null>;
  inspect?: RunDeps['inspect'];
} = {}): Fake {
  const pollQueue = opts.pollQueue ?? [];
  const finishQueue = opts.finishQueue ?? [];
  const calls: Fake['calls'] = {
    inspect: [], upload: [], epoch: 0, submit: [], poll: 0, stopJob: [], startFinish: [], finishStatus: 0, cancelFinish: [], wait: [],
  };
  const events: string[] = [];
  const deps: RunDeps = {
    inspect: opts.inspect ?? (async (path) => {
      calls.inspect.push(path);
      const key = path.split('/').pop()?.replace(/\.mp4$/, '') ?? path;
      return { sourceId: `src-${key}`, fpsNumerator: 30000, fpsDenominator: 1001 };
    }),
    upload: async (sourceId) => {
      calls.upload.push(sourceId);
      return `input/${sourceId}.mp4`;
    },
    epoch: async () => { calls.epoch++; return 7; },
    // By default an enhanced video is as long as its source's cut (the lengths the other tests expect).
    measure: async () => undefined,
    submit: async (intent, epoch) => {
      calls.submit.push({ intent, epoch });
      events.push(`submit:${intent.sourceVideo}`);
      return job(`job-${calls.submit.length}`, 'running');
    },
    poll: async () => {
      calls.poll++;
      const next = pollQueue.shift() ?? [];
      events.push(`poll:${next.map(j => `${j.id}:${j.state}`).join(',')}`);
      return next;
    },
    withdraw: async () => false,
    stopJob: async (j) => { calls.stopJob.push(j); return { ...j, state: 'cancelled' }; },
    outputPath: (j) => (j.state === 'succeeded' ? `/enhanced/${j.id}.mp4` : undefined),
    startFinish: opts.startFinish ?? (async (request) => {
      calls.startFinish.push(request);
      return finish({ id: `fin-${calls.startFinish.length}`, state: 'running', progress: 0 });
    }),
    finishStatus: async () => {
      calls.finishStatus++;
      return finishQueue.shift() ?? finish({ state: 'succeeded', path: '/export/final.mp4' });
    },
    cancelFinish: async (id) => { calls.cancelFinish.push(id); return true; },
    wait: async (ms) => { calls.wait.push(ms); opts.wait?.(ms); },
    seed: () => 42,
  };
  return { deps, calls, events };
}

const run = async (
  plan: TveBuiltPlan, ctx: RunContext, fake: Fake, signal: RunSignal = { stopped: false },
): Promise<{ result: Record<string, ItemRun>; updates: [string, ItemRun][] }> => {
  const updates: [string, ItemRun][] = [];
  const result = await runPlan(plan, ctx, fake.deps, (key, r) => updates.push([key, r]), signal);
  return { result, updates };
};

describe('an unclear status answer', () => {
  const plan: TveBuiltPlan = { enhance: [{ item: planItem('a'), skipAudioEnhance: false }], finish: [{ group: '', items: [planItem('a')] }], idle: [] };
  const ctx = makeCtx({ infos: infosFor({ a: { seconds: 10, hasAudio: true } }) });
  it('does not fail an item whose job goes on', async () => {
    const fake = fakeDeps({ pollQueue: [[job('job-1', 'unknown')], [job('job-1', 'running')], [job('job-1', 'succeeded')]] });
    expect((await run(plan, ctx, fake)).result.a.state).toBe('done');
  });
  it('fails it when no clear answer comes any more', async () => {
    const fake = fakeDeps({ pollQueue: Array.from({ length: 200 }, () => [job('job-1', 'unknown')]) });
    expect((await run(plan, ctx, fake)).result.a.state).toBe('failed');
    expect(fake.calls.poll).toBe(UNKNOWN_READS);
  });
});

describe('Stop while a job waits for its turn', () => {
  it('withdraws it, sends nothing and stops the rest', async () => {
    const plan: TveBuiltPlan = { enhance: [{ item: planItem('a'), skipAudioEnhance: false }, { item: planItem('b'), skipAudioEnhance: false }], finish: [], idle: [] };
    const signal = { stopped: false };
    const fake = fakeDeps({ wait: () => { signal.stopped = true; } });
    let refuse!: (e: Error) => void; let withdrawn = 0;
    fake.deps.submit = () => new Promise((_, reject) => { refuse = reject; });
    fake.deps.withdraw = async () => { withdrawn++; refuse(new Error('Workbench preparation discarded by Stop')); return true; };
    const { result } = await run(plan, makeCtx({ infos: infosFor({ a: { seconds: 5, hasAudio: true }, b: { seconds: 5, hasAudio: true } }) }), fake, signal);
    expect(withdrawn).toBe(1);
    expect([result.a.state, result.b.state]).toEqual(['stopped', 'stopped']);
    expect(fake.calls.stopJob).toEqual([]);
  });
});

describe('runPlan', () => {
  it('two-item full run: sequential enhance then one group export with enhanced paths and trim/audio rules', async () => {
    const a = planItem('a', { cut: { start: 1, end: 4 }, group: 'G' });
    const b = planItem('b', { group: 'G' });
    const plan: TveBuiltPlan = {
      enhance: [{ item: a, skipAudioEnhance: false }, { item: b, skipAudioEnhance: false }],
      finish: [{ group: 'G', items: [a, b] }],
      idle: [],
    };
    const watermark = { path: '/wm.png', position: 'bottom-right' as const, size: 10, opacity: 0.5, margin: 4 };
    const ctx = makeCtx({
      infos: infosFor({ a: { seconds: 10, hasAudio: true }, b: { seconds: 12, hasAudio: false } }),
      watermark,
    });
    const fake = fakeDeps({
      pollQueue: [
        [job('job-1', 'running')],
        [job('job-1', 'succeeded')],
        [job('job-2', 'running')],
        [job('job-2', 'succeeded')],
      ],
      finishQueue: [
        finish({ id: 'fin-1', state: 'running', progress: 0.5 }),
        finish({ id: 'fin-1', state: 'succeeded', path: '/export/group.mp4' }),
      ],
    });
    const { result, updates } = await run(plan, ctx, fake);
    expect(updates.slice(0, 2)).toEqual([['a', { state: 'waiting' }], ['b', { state: 'waiting' }]]);
    expect(result.a).toEqual({ state: 'done', output: '/export/group.mp4' });
    expect(result.b).toEqual({ state: 'done', output: '/export/group.mp4' });
    expect(fake.events).toEqual([
      'submit:input/src-a.mp4',
      'poll:job-1:running',
      'poll:job-1:succeeded',
      'submit:input/src-b.mp4',
      'poll:job-2:running',
      'poll:job-2:succeeded',
    ]);
    expect(fake.calls.startFinish).toHaveLength(1);
    expect(fake.calls.startFinish[0].clips).toEqual([
      // P-09d: the trimmed item was enhanced from its cut range, so its output is exported whole.
      { path: '/enhanced/job-1.mp4', start: 0, end: 3, audio: true },
      { path: '/enhanced/job-2.mp4', start: 0, end: 12, audio: false },
    ]);
    expect(fake.calls.submit[0].intent.sourceRange).toEqual({ start: 1, duration: 3 });
    expect(fake.calls.submit[1].intent.sourceRange).toBeUndefined();
    expect(fake.calls.startFinish[0].quality).toBe('high');
    expect(fake.calls.startFinish[0].watermark).toBe(watermark);
    expect(updates.some(([k, r]) => k === 'a' && r.state === 'exporting' && r.progress === 0.5)).toBe(true);
  });

  it('pass-through when videoPost returns undefined: no submit, export uses the original path', async () => {
    const a = planItem('a', { enhance: { ...defaultTve } }); // denoise off -> undefined
    const plan: TveBuiltPlan = {
      enhance: [{ item: a, skipAudioEnhance: false }],
      finish: [{ group: null, items: [a] }],
      idle: [],
    };
    const fake = fakeDeps();
    const { result } = await run(plan, makeCtx({ infos: infosFor({ a: { seconds: 8, hasAudio: true } }) }), fake);
    expect(fake.calls.submit).toEqual([]);
    expect(fake.calls.inspect).toEqual([]);
    expect(result.a).toEqual({ state: 'done', output: '/export/final.mp4' });
    expect(fake.calls.startFinish[0].clips).toEqual([{ path: '/v/a.mp4', start: 0, end: 8, audio: true }]);
    expect('watermark' in fake.calls.startFinish[0]).toBe(false);
  });

  it('a failed enhance skips its group export but an independent single-item export still runs', async () => {
    const a = planItem('a', { group: 'G' });
    const b = planItem('b', { group: 'G' });
    const c = planItem('c');
    const plan: TveBuiltPlan = {
      enhance: [
        { item: a, skipAudioEnhance: false },
        { item: b, skipAudioEnhance: false },
        { item: c, skipAudioEnhance: false },
      ],
      finish: [{ group: 'G', items: [a, b] }, { group: null, items: [c] }],
      idle: [],
    };
    const fake = fakeDeps({
      pollQueue: [
        [job('job-1', 'failed', 'boom')],
        [job('job-2', 'succeeded')],
        [job('job-3', 'succeeded')],
      ],
    });
    const ctx = makeCtx({
      infos: infosFor({ a: { seconds: 10, hasAudio: true }, b: { seconds: 10, hasAudio: true }, c: { seconds: 6, hasAudio: true } }),
    });
    const { result } = await run(plan, ctx, fake);
    expect(result.a).toEqual({ state: 'failed', error: 'boom' });
    expect(result.b).toEqual({ state: 'skipped' });
    expect(result.c).toEqual({ state: 'done', output: '/export/final.mp4' });
    expect(fake.calls.startFinish).toHaveLength(1);
    expect(fake.calls.startFinish[0].clips).toEqual([{ path: '/enhanced/job-3.mp4', start: 0, end: 6, audio: true }]);
  });

  it('Save dialog cancelled (startFinish null) -> skipped', async () => {
    const a = planItem('a');
    const plan: TveBuiltPlan = {
      enhance: [{ item: a, skipAudioEnhance: false }],
      finish: [{ group: null, items: [a] }],
      idle: [],
    };
    const fake = fakeDeps({
      pollQueue: [[job('job-1', 'succeeded')]],
      startFinish: async () => null,
    });
    const { result } = await run(plan, makeCtx({ infos: infosFor({ a: { seconds: 5, hasAudio: true } }) }), fake);
    expect(result.a).toEqual({ state: 'skipped' });
    expect(fake.calls.finishStatus).toBe(0);
  });

  it('stop while a job is polling: stopJob called once, item and later items stopped, no export', async () => {
    const a = planItem('a');
    const b = planItem('b');
    const plan: TveBuiltPlan = {
      enhance: [{ item: a, skipAudioEnhance: false }, { item: b, skipAudioEnhance: false }],
      finish: [{ group: null, items: [a] }, { group: null, items: [b] }],
      idle: [],
    };
    const signal: RunSignal = { stopped: false };
    const fake = fakeDeps({ wait: () => { signal.stopped = true; } });
    const { result } = await run(plan, makeCtx({ infos: infosFor({ a: { seconds: 5, hasAudio: true }, b: { seconds: 5, hasAudio: true } }) }), fake, signal);
    expect(fake.calls.stopJob).toHaveLength(1);
    expect(fake.calls.stopJob[0].id).toBe('job-1');
    expect(fake.calls.submit).toHaveLength(1);
    expect(fake.calls.startFinish).toEqual([]);
    expect(result.a).toEqual({ state: 'stopped' });
    expect(result.b).toEqual({ state: 'stopped' });
  });

  it('stop while exporting cancels the finish and stops the item', async () => {
    const a = planItem('a');
    const plan: TveBuiltPlan = {
      enhance: [{ item: a, skipAudioEnhance: false }],
      finish: [{ group: null, items: [a] }],
      idle: [],
    };
    const signal: RunSignal = { stopped: false };
    const fake = fakeDeps({
      pollQueue: [[job('job-1', 'succeeded')]],
      wait: (ms) => { if (ms === 500) signal.stopped = true; },
    });
    const { result } = await run(plan, makeCtx({ infos: infosFor({ a: { seconds: 5, hasAudio: true } }) }), fake, signal);
    expect(fake.calls.cancelFinish).toEqual(['fin-1']);
    expect(result.a).toEqual({ state: 'stopped' });
  });

  it('a per-item plan of a grouped item (finish empty) ends enhanced', async () => {
    const a = planItem('a', { group: 'G' });
    const plan: TveBuiltPlan = {
      enhance: [{ item: a, skipAudioEnhance: false }],
      finish: [],
      idle: [],
    };
    const fake = fakeDeps({ pollQueue: [[job('job-1', 'succeeded')]] });
    const { result } = await run(plan, makeCtx({ infos: infosFor({ a: { seconds: 5, hasAudio: true } }) }), fake);
    expect(result.a).toEqual({ state: 'enhanced', output: '/enhanced/job-1.mp4' });
    expect(fake.calls.startFinish).toEqual([]);
  });

  it('submitted intent shape: recipe, version, uploaded source, rounded frameRate, seed, output passthrough', async () => {
    const a = planItem('a');
    const plan: TveBuiltPlan = {
      enhance: [{ item: a, skipAudioEnhance: false }],
      finish: [],
      idle: [],
    };
    const post: VideoPost = { rtx: { denoise: 'Ultra' } };
    const ctx = makeCtx({ videoPost: () => post, infos: infosFor({ a: { seconds: 5, hasAudio: true } }) });
    const fake = fakeDeps({ pollQueue: [[job('job-1', 'succeeded')]] });
    await run(plan, ctx, fake);
    expect(fake.calls.submit).toHaveLength(1);
    expect(fake.calls.submit[0].epoch).toBe(7);
    const intent = fake.calls.submit[0].intent;
    expect(intent.recipeId).toBe('video-enhance');
    expect(intent.version).toBe(1);
    expect(intent.sourceVideo).toBe('input/src-a.mp4');
    expect(intent.frameRate).toBe(29.97);
    expect(intent.seed).toBe(42);
    expect(intent.videoPost).toBe(post);
    expect(intent.output).toBe(ctx.output);
  });

  it('unreadable source (inspect null) fails the item and continues', async () => {
    const a = planItem('a');
    const b = planItem('b');
    const plan: TveBuiltPlan = {
      enhance: [{ item: a, skipAudioEnhance: false }, { item: b, skipAudioEnhance: false }],
      finish: [],
      idle: [],
    };
    const fake = fakeDeps({
      inspect: async (path) => (path === '/v/a.mp4' ? null : { sourceId: 'src-b', fpsNumerator: 24, fpsDenominator: 1 }),
      pollQueue: [[job('job-1', 'succeeded')]],
    });
    const { result } = await run(plan, makeCtx({ infos: infosFor({ a: { seconds: 5, hasAudio: true }, b: { seconds: 5, hasAudio: true } }) }), fake);
    expect(result.a).toEqual({ state: 'failed', error: 'The video cannot be read.' });
    expect(result.b).toEqual({ state: 'enhanced', output: '/enhanced/job-1.mp4' });
  });
});

describe('runPlan robustness (review additions)', () => {
  it('a transient poll failure is retried; five in a row fail only that item', async () => {
    const a = planItem('a');
    const plan: TveBuiltPlan = { enhance: [{ item: a, skipAudioEnhance: false }], finish: [], idle: [] };
    // One failure, then success: the item is enhanced.
    const flaky = fakeDeps({ pollQueue: [[job('job-1', 'succeeded')]] });
    const realPoll = flaky.deps.poll;
    let failures = 1;
    flaky.deps.poll = async () => { if (failures-- > 0) throw new Error('transport'); return realPoll(); };
    const ok = await runPlan(plan, makeCtx(), flaky.deps, () => {}, { stopped: false });
    expect(ok.a).toEqual({ state: 'enhanced', output: '/enhanced/job-1.mp4' });
    // Always failing: the item fails after five attempts instead of rejecting the run.
    const broken = fakeDeps();
    let attempts = 0;
    broken.deps.poll = async () => { attempts++; throw new Error('backend down'); };
    const bad = await runPlan(plan, makeCtx(), broken.deps, () => {}, { stopped: false });
    expect(attempts).toBe(5);
    expect(bad.a).toEqual({ state: 'failed', error: 'backend down' });
  });

  it('an export whose status never comes back fails after twenty empty answers', async () => {
    const a = planItem('a', { enhance: null, exported: true });
    const plan: TveBuiltPlan = { enhance: [], finish: [{ group: null, items: [a] }], idle: [] };
    const fake = fakeDeps();
    let asked = 0;
    fake.deps.finishStatus = async () => { asked++; return null; };
    const runs = await runPlan(plan, makeCtx({ infos: infosFor({ a: { seconds: 4, hasAudio: true } }) }), fake.deps, () => {}, { stopped: false });
    expect(asked).toBe(20);
    expect(runs.a).toEqual({ state: 'failed', error: 'The export status was lost.' });
  });
});

describe('cut handling (P-09d)', () => {
  it('a pass-through item (nothing enabled) is trimmed in the export instead', async () => {
    const a = planItem('a', { cut: { start: 2, end: 5 }, enhance: { ...defaultTve }, exported: true });
    const plan: TveBuiltPlan = { enhance: [{ item: a, skipAudioEnhance: false }], finish: [{ group: null, items: [a] }], idle: [] };
    const fake = fakeDeps();
    await runPlan(plan, makeCtx({ infos: infosFor({ a: { seconds: 10, hasAudio: true } }) }), fake.deps, () => {}, { stopped: false });
    expect(fake.calls.submit).toHaveLength(0);
    expect(fake.calls.startFinish[0].clips).toEqual([{ path: '/v/a.mp4', start: 2, end: 5, audio: true }]);
  });
});

describe('runPlan while something else is busy, or Stop comes at an awkward moment', () => {
  const single = (): TveBuiltPlan => { const a = planItem('a'); return { enhance: [{ item: a, skipAudioEnhance: false }], finish: [{ group: null, items: [a] }], idle: [] }; };
  const ctx = () => makeCtx({ infos: infosFor({ a: { seconds: 5.167, hasAudio: true } }) });

  it('exports an enhanced video at the length it really has', async () => {
    // A seamless loop makes 109 of 124 frames; asking for the original length was refused as a bad trim.
    const f = fakeDeps({ pollQueue: [[job('job-1', 'succeeded')]] });
    f.deps.measure = async path => { expect(path).toBe('/enhanced/job-1.mp4'); return 4.542; };
    await run(single(), ctx(), f);
    expect(f.calls.startFinish[0].clips).toEqual([{ path: '/enhanced/job-1.mp4', start: 0, end: 4.542, audio: true }]);
  });

  it('Stop during inspection, upload or admission submits no job', async () => {
    for (const at of ['inspect', 'upload', 'epoch'] as const) {
      const f = fakeDeps(), signal = { stopped: false };
      const real = f.deps[at] as (...a: unknown[]) => Promise<unknown>;
      (f.deps as unknown as Record<string, unknown>)[at] = async (...a: unknown[]) => { signal.stopped = true; return real(...a); };
      const { result } = await run(single(), ctx(), f, signal);
      expect([at, f.calls.submit.length, result.a.state]).toEqual([at, 0, 'stopped']);
    }
  });

  it('a job that started just before Stop is interrupted, not only reported as stopped', async () => {
    const signal = { stopped: false };
    const f = fakeDeps({ wait: () => { signal.stopped = true; } });
    const submit = f.deps.submit;
    f.deps.submit = async (i, e) => ({ ...await submit(i, e), state: 'queued' });
    // Cancelling a queued job that has started meanwhile sends nothing and answers `running`.
    f.deps.stopJob = async j => { f.calls.stopJob.push(j); return { ...j, state: j.state === 'running' ? 'cancelled' : 'running' }; };
    const { result } = await run(single(), ctx(), f, signal);
    expect([f.calls.stopJob.map(j => j.state), result.a.state]).toEqual([['queued', 'running'], 'stopped']);
  });

  it('a job whose real state only the first Stop reveals is stopped with a second one', async () => {
    for (const [seen, real] of [['unknown', 'queued'], ['unknown', 'running'], ['running', 'queued']] as const) {
      const signal = { stopped: false };
      const f = fakeDeps({ wait: () => { signal.stopped = true; } });
      f.deps.stopJob = async j => { f.calls.stopJob.push(j); return { ...j, state: j.state === real ? 'cancelled' : real }; };
      const submit = f.deps.submit; f.deps.submit = async (...a) => ({ ...await submit(...a), state: seen });
      const { result } = await run(single(), ctx(), f, signal);
      expect([f.calls.stopJob.map(j => j.state), result.a.state]).toEqual([[seen, real], 'stopped']);
    }
  });

  it('a Stop that came back without a stopped job is shown as failed', async () => {
    for (const answer of [{ state: 'unknown', error: 'reply lost' }, { state: 'running', error: 'rejected' }, { state: 'queued' }] as const) {
      const signal = { stopped: false };
      const f = fakeDeps({ wait: () => { signal.stopped = true; } });
      f.deps.stopJob = async j => ({ ...j, ...answer });
      const { result } = await run(single(), ctx(), f, signal);
      expect([answer.state, result.a.state]).toEqual([answer.state, 'failed']);
      expect(result.a.error).toBe('error' in answer ? answer.error : 'The job could not be stopped.');
    }
  });

  it('a Stop the backend refuses is shown, and the run ends', async () => {
    const signal = { stopped: false };
    const f = fakeDeps({ wait: () => { signal.stopped = true; } });
    f.deps.stopJob = async () => { throw new Error('backend gone'); };
    const { result } = await run(single(), ctx(), f, signal);
    expect(result.a).toEqual({ state: 'failed', error: 'backend gone' });
  });

  it('waits for the inspection and the export slot instead of failing the item', async () => {
    let looks = 0, starts = 0;
    const f = fakeDeps({
      pollQueue: [[job('job-1', 'succeeded')]],
      inspect: async () => { if (looks++ < 2) throw new Error('VIDEO_BUSY: A video inspection is already open'); return { sourceId: 'src-a', fpsNumerator: 24, fpsDenominator: 1 }; },
      startFinish: async () => { if (starts++ < 2) throw 'TVE_FINISH_BUSY'; return finish(); },
    });
    f.deps.finishStatus = async () => finish({ state: 'succeeded', path: '/export/final.mp4' });
    expect((await run(single(), ctx(), f)).result.a.state).toBe('done');
  });

  it('Stop ends the wait for a busy slot', async () => {
    const signal = { stopped: false };
    const f = fakeDeps({ wait: () => { signal.stopped = true; }, inspect: async () => { throw new Error('VIDEO_BUSY: open'); } });
    expect((await run(single(), ctx(), f, signal)).result.a.state).toBe('stopped');
    const g = fakeDeps({ startFinish: async () => { throw 'TVE_FINISH_BUSY'; } }), later = { stopped: false };
    g.deps.wait = async () => { later.stopped = true; };
    const a = planItem('a', { enhance: null });
    expect((await run({ enhance: [], finish: [{ group: null, items: [a] }], idle: [] }, ctx(), g, later)).result.a.state).toBe('stopped');
  });

  it('another export in the one native slot is never taken for this one', async () => {
    const f = fakeDeps({ finishQueue: [finish({ id: 'someone-else', state: 'succeeded', path: '/export/other.mp4' }), finish({ id: 'fin-1', state: 'succeeded', path: '/export/mine.mp4' })], pollQueue: [[job('job-1', 'succeeded')]] });
    expect((await run(single(), ctx(), f)).result.a.output).toBe('/export/mine.mp4');
  });
});
