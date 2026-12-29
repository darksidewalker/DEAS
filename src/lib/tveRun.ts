import { namingOptions } from './outputNaming.ts';
import type { TveBuiltPlan } from './tvePlan';
import { UNKNOWN_READS, type JobStatus } from './jobs';
import type { FinishQuality, FinishRequest, FinishStatus, FinishWatermark } from './tveFinish';
import type { VideoEnhanceIntentV1, VideoOutput, VideoPost } from './videoIntent';
import type { TvePref } from '../features/studio/TvePostControls';

/** Pure TVE queue runner (PLAN P-09c): enhance each plan item on the backend one at a time, then export each finish step. No React, no direct IPC. */

export type ItemRunState = 'waiting' | 'enhancing' | 'enhanced' | 'exporting' | 'done' | 'failed' | 'skipped' | 'stopped';

/** `trimmed`: the enhanced output already is the item's cut (the job read only that range, PLAN P-09d); `seconds`: its measured length. */
export interface ItemRun { state: ItemRunState; jobId?: string; output?: string; error?: string; progress?: number; trimmed?: boolean; seconds?: number }

export interface RunDeps {
  inspect(path: string): Promise<{ sourceId?: string; fpsNumerator: number; fpsDenominator: number } | null>;
  upload(sourceId: string): Promise<string>; // backend input name
  epoch(): Promise<number>; // admission epoch
  submit(intent: VideoEnhanceIntentV1, epoch: number): Promise<JobStatus>; // may wait for its turn before there is a job
  withdraw(): Promise<boolean>; // ends that wait; false when the job is already there
  poll(): Promise<JobStatus[]>; // current Workbench jobs
  stopJob(job: JobStatus): Promise<JobStatus>; // the job as the backend sees it afterwards
  outputPath(job: JobStatus): string | undefined; // local path of the job's final video
  measure(path: string): Promise<number | undefined>; // length of an enhanced video in seconds, as the export reads it
  startFinish(request: FinishRequest): Promise<FinishStatus | null>; // null = Save dialog cancelled
  finishStatus(): Promise<FinishStatus | null>;
  cancelFinish(id: string): Promise<unknown>;
  wait(ms: number): Promise<void>;
  seed(): number;
}

export interface RunContext {
  output: VideoOutput; // enhance output settings, passed through unchanged
  videoPost(p: TvePref): VideoPost | undefined; // undefined = the item's settings enable nothing
  infos: Record<string, { seconds: number; hasAudio: boolean }>; // by item key
  quality: FinishQuality;
  watermark?: FinishWatermark;
}

export interface RunSignal { stopped: boolean }

/** The one native inspection or export slot is taken for the moment (a file being read, a manual export). */
const isBusy = (e: unknown): boolean => /^(Error: )?(VIDEO_BUSY|TVE_FINISH_BUSY)/.test(String(e));

/** Calls `step`, waiting for as long as its native slot is busy; `null` when Stop came first. */
async function whenFree<T>(step: () => Promise<T>, deps: RunDeps, signal: RunSignal): Promise<{ value: T } | null> {
  while (!signal.stopped) {
    try { return { value: await step() }; }
    catch (e) { if (!isBusy(e)) throw e; }
    await deps.wait(500);
  }
  return null;
}

export async function runPlan(
  plan: TveBuiltPlan,
  ctx: RunContext,
  deps: RunDeps,
  onUpdate: (key: string, run: ItemRun) => void,
  signal: RunSignal,
): Promise<Record<string, ItemRun>> {
  const runs: Record<string, ItemRun> = {};
  const set = (key: string, run: ItemRun): void => {
    runs[key] = run;
    onUpdate(key, run);
  };

  // Start: every item in enhance or finish begins waiting, in enhance-then-finish order, de-duplicated.
  const keys: string[] = [];
  const seen = new Set<string>();
  const addKey = (key: string): void => {
    if (!seen.has(key)) {
      seen.add(key);
      keys.push(key);
    }
  };
  for (const step of plan.enhance) addKey(step.item.key);
  for (const step of plan.finish) for (const item of step.items) addKey(item.key);
  for (const key of keys) set(key, { state: 'waiting' });

  const stopFromEnhance = (index: number): void => {
    const remaining = new Set<string>();
    for (let j = index; j < plan.enhance.length; j++) remaining.add(plan.enhance[j].item.key);
    for (const step of plan.finish) for (const item of step.items) remaining.add(item.key);
    for (const key of remaining) {
      if (runs[key]?.state === 'waiting' || runs[key]?.state === 'enhancing') set(key, { state: 'stopped' });
    }
  };
  const stopFromFinish = (index: number): void => {
    for (let j = index; j < plan.finish.length; j++) {
      for (const item of plan.finish[j].items) {
        const state = runs[item.key]?.state;
        if (state === 'waiting' || state === 'enhancing' || state === 'enhanced' || state === 'exporting') {
          set(item.key, { state: 'stopped' });
        }
      }
    }
  };

  // Enhance phase, strictly sequential in plan.enhance order.
  for (let i = 0; i < plan.enhance.length; i++) {
    const step = plan.enhance[i];
    const key = step.item.key;
    if (signal.stopped) {
      stopFromEnhance(i);
      return runs;
    }
    const vp = ctx.videoPost(step.item.enhance!);
    if (vp === undefined) {
      set(key, { state: 'enhanced', output: step.item.path });
      continue;
    }
    let job: JobStatus;
    try {
      // Stop is looked at after every step: nothing may be submitted once it was pressed.
      const looked = await whenFree(() => deps.inspect(step.item.path), deps, signal);
      if (!looked || signal.stopped) { stopFromEnhance(i); return runs; }
      const info = looked.value;
      if (!info || !info.sourceId) {
        set(key, { state: 'failed', error: 'The video cannot be read.' });
        continue;
      }
      const name = await deps.upload(info.sourceId);
      const epoch = signal.stopped ? 0 : await deps.epoch();
      if (signal.stopped) { stopFromEnhance(i); return runs; }
      let sent = false;
      const submission = deps.submit({
        recipeId: 'video-enhance',
        version: 1,
        sourceVideo: name,
        frameRate: Number((info.fpsNumerator / info.fpsDenominator).toFixed(3)),
        seed: deps.seed(),
        videoPost: vp,
        ...namingOptions(step.item.enhance?.nameStages),
        output: ctx.output,
        // A cut is enhanced as just that range, so the GPU never processes discarded frames and no
        // extra encode happens before enhancement (P-09d).
        ...(step.item.cut ? { sourceRange: { start: step.item.cut.start, duration: step.item.cut.end - step.item.cut.start } } : {}),
      }, epoch);
      const settled = submission.then(() => { sent = true; }, () => { sent = true; });
      while (!sent) {
        await Promise.race([settled, deps.wait(250)]);
        if (!sent && signal.stopped) await deps.withdraw().catch(() => false);
      }
      job = await submission;
    } catch (e) {
      // Withdrawn while it waited for its turn: nothing was sent.
      if (signal.stopped && String(e).includes('discarded by Stop')) { stopFromEnhance(i); return runs; }
      set(key, { state: 'failed', error: e instanceof Error ? e.message : String(e) });
      continue;
    }
    set(key, { state: 'enhancing', jobId: job.id });
    let current = job;
    let pollErrors = 0, unknown = 0;
    while (true) {
      await deps.wait(1000);
      if (signal.stopped) {
        try {
          // A Stop fits one state. When the job turns out to be in another (it started meanwhile, or read `unknown`), nothing was
          // sent and the answer names the real one: stop that.
          let sent = current, after = await deps.stopJob(sent);
          for (let more = 0; more < 2 && (after.state === 'queued' || after.state === 'running') && after.state !== sent.state; more++) {
            sent = after;
            after = await deps.stopJob(sent);
          }
          // An interrupted job may still read `running` for a moment; anything else that is not over goes on in the backend.
          const going = after.state === 'unknown' || after.state === 'queued' || after.state === 'running' && (!!after.error || sent.state !== 'running');
          if (going) set(key, { state: 'failed', error: after.error ?? 'The job could not be stopped.' });
        } catch (e) { set(key, { state: 'failed', error: e instanceof Error ? e.message : String(e) }); }
        stopFromEnhance(i);
        return runs;
      }
      // A failed poll (backend hiccup) is retried; only five in a row fail the item.
      let jobs: JobStatus[];
      try { jobs = await deps.poll(); pollErrors = 0; }
      catch (e) {
        if (++pollErrors < 5) continue;
        set(key, { state: 'failed', error: e instanceof Error ? e.message : String(e) });
        break;
      }
      const found = jobs.find(j => j.id === job.id);
      if (!found) {
        set(key, { state: 'failed', error: 'The job left the queue.' });
        break;
      }
      current = found;
      if (found.state === 'succeeded') {
        const out = deps.outputPath(found);
        // Enhancing may change the length (a seamless loop drops frames), and the export refuses a range outside the file.
        const seconds = out ? await deps.measure(out).catch(() => undefined) : undefined;
        if (out) set(key, { state: 'enhanced', output: out, ...(step.item.cut ? { trimmed: true } : {}), ...(seconds ? { seconds } : {}) });
        else set(key, { state: 'failed', error: 'The job finished without a video.' });
        break;
      }
      unknown = found.state === 'unknown' ? unknown + 1 : 0;
      if (found.state === 'failed' || found.state === 'cancelled' || unknown >= UNKNOWN_READS) {
        set(key, { state: 'failed', error: found.error ?? found.state });
        break;
      }
      set(key, { state: 'enhancing', jobId: found.id });
    }
  }

  // Finish phase, strictly sequential in plan.finish order.
  for (let i = 0; i < plan.finish.length; i++) {
    const step = plan.finish[i];
    if (signal.stopped) {
      stopFromFinish(i);
      return runs;
    }
    if (step.items.some(it => runs[it.key]?.state === 'failed' || runs[it.key]?.state === 'stopped')) {
      for (const it of step.items) {
        if (runs[it.key]?.state !== 'failed' && runs[it.key]?.state !== 'stopped') set(it.key, { state: 'skipped' });
      }
      continue;
    }
    const request: FinishRequest = {
      clips: step.items.map(it => {
        const run = runs[it.key];
        const enhanced = run?.state === 'enhanced';
        // What a job made is exported whole, at its real length; otherwise the cut applies here.
        if (enhanced && (run.seconds || run.trimmed && it.cut)) return { path: run.output!, start: 0, end: run.seconds ?? it.cut!.end - it.cut!.start, audio: it.audio && ctx.infos[it.key].hasAudio };
        return {
          path: enhanced ? run.output! : it.path,
          start: it.cut?.start ?? 0,
          end: it.cut?.end ?? ctx.infos[it.key].seconds,
          audio: it.audio && ctx.infos[it.key].hasAudio,
        };
      }),
      quality: ctx.quality,
      ...(ctx.watermark ? { watermark: ctx.watermark } : {}),
    };
    for (const it of step.items) set(it.key, { state: 'exporting' });
    let status: FinishStatus | null;
    try {
      const started = await whenFree(() => deps.startFinish(request), deps, signal);
      if (!started) { stopFromFinish(i); return runs; }
      status = started.value;
    } catch (e) {
      const error = e instanceof Error ? e.message : String(e);
      for (const it of step.items) set(it.key, { state: 'failed', error });
      continue;
    }
    if (status === null) {
      for (const it of step.items) set(it.key, { state: 'skipped' });
      continue;
    }
    let currentStatus = status;
    let lost = 0;
    while (true) {
      await deps.wait(500);
      if (signal.stopped) {
        await deps.cancelFinish(currentStatus.id);
        stopFromFinish(i);
        return runs;
      }
      // The native export status is retried on errors; twenty empty or failed answers in a row mean it was lost.
      let next: FinishStatus | null;
      try { next = await deps.finishStatus(); } catch { next = null; }
      // The slot may already hold another export (one started by hand in Finish): that is not this one's result.
      if (next && next.id !== currentStatus.id) next = null;
      if (next === null) {
        if (++lost < 20) continue;
        for (const it of step.items) set(it.key, { state: 'failed', error: 'The export status was lost.' });
        break;
      }
      lost = 0;
      currentStatus = next;
      if (next.state === 'running') {
        for (const it of step.items) set(it.key, { state: 'exporting', progress: next.progress });
        continue;
      }
      if (next.state === 'succeeded') {
        for (const it of step.items) set(it.key, { state: 'done', output: next.path ?? undefined });
        break;
      }
      if (next.state === 'failed') {
        for (const it of step.items) set(it.key, { state: 'failed', error: next.error ?? 'Export failed' });
        break;
      }
      for (const it of step.items) set(it.key, { state: 'stopped' });
      break;
    }
  }

  return runs;
}
