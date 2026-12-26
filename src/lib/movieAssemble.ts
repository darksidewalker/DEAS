/**
 * Movie Maker assembly (UX-22d6): joins the recorded shot clips, in plan order, into one film with the existing model-free Join clips
 * recipe (`h3-join`, kind `files`) — no second assembler and no new join semantics. Shots are cuts, so the join is a plain ordered
 * concatenation with the pack's own preflight; the result is recorded on the final item. Every backend/native step is injectable.
 * When the backend join cannot make the film (refused, failed, never admitted), the same clips are stitched natively with FFmpeg
 * (`native_movie_stitch`, hard cuts) instead, and the result says why — so a finished set of scenes always ends in a film.
 */
import { sceneFamily, completeItem, ownTrackSeconds, songMode, type MovieManifest } from './movieManifest.ts';
import type { H3JoinIntentV1 } from './videoIntent.ts';

const VIDEO = /\.(mp4|webm|mkv|mov)$/i;
/** `blend`: crossfade seconds into this clip (a *Blend* transition); unset = hard cut (or the seamless continuation's own cut). */
export interface AssemblyClip { id: string; title: string; path: string; seconds?: number; blend?: number; /** Music video, or the last scene of a film to a track: how long the clip plays, cut to the frame. */ trim?: number }
export type AssemblyPlan = { ok: true; clips: AssemblyClip[]; expectedSeconds: number | undefined; /** Clips of different model families: only the native stitch brings them to one format. */ mixed?: true } | { ok: false; missing: { id: string; title: string; why: 'none' | 'outdated' | 'failed' | 'not-a-clip' }[] };

/** The ordered clips to join, or which shots keep the film from being assembled (not made, outdated, failed, not a video file, continued). */
export function assemblyPlan(m: MovieManifest): AssemblyPlan {
  const shots = m.items.filter(i => i.kind === 'segment');
  const missing: { id: string; title: string; why: 'none' | 'outdated' | 'failed' | 'not-a-clip' }[] = [];
  const clips: AssemblyClip[] = [];
  shots.forEach(s => {
    const result = s.revisions.find(r => r.n === s.revision)?.result;
    const why = s.state === 'stale' ? 'outdated' : s.state === 'failed' ? 'failed' : s.state !== 'done' || !result ? 'none' : !VIDEO.test(result.outputId) ? 'not-a-clip' : undefined;
    if (why) missing.push({ id: s.id, title: s.title || s.id, why });
    else clips.push({ id: s.id, title: s.title, path: result!.outputId, ...(result!.seconds ? { seconds: result!.seconds } : {}), ...(songMode(m) ? { trim: s.seconds } : s.blend && !s.continuous && clips.length ? { blend: s.blend } : {}) });
  });
  if (!shots.length) return { ok: false, missing: [] };
  if (missing.length) return { ok: false, missing };
  const known = clips.every(c => c.seconds !== undefined);
  // A film to the user's own track ends with it: MiniMax H3 makes whole steps only, so the last scene may be a few frames too long.
  const film = clips.reduce((a, c) => a + (c.seconds ?? 0) - (c.blend ?? 0), 0), track = songMode(m) ? undefined : ownTrackSeconds(m), over = known && track ? film - track : 0;
  const last = clips[clips.length - 1];
  if (over > 0.5 / 24 && over <= 1 && clips.length > 1 && last.seconds! - over >= Math.max(1, 2 * (last.blend ?? 0))) for (const c of clips) c.trim = c === last ? Math.round((c.seconds! - over) * 24) / 24 : c.seconds;
  return { ok: true, clips, ...(shots.some(s => sceneFamily(m, s)) ? { mixed: true as const } : {}), expectedSeconds: known ? Math.round(clips.reduce((a, c) => a + (songMode(m) ? c.seconds! : c.trim ?? c.seconds!) - (c.blend ?? 0), 0) * 1000) / 1000 : undefined };
}

export interface AssembleDeps {
  inspect: (path: string) => Promise<{ sourceId?: string; blockers: string[]; durationSeconds: number | null } | null>;
  upload: (sourceId: string) => Promise<string>;
  preflight: (filenames: string[]) => Promise<{ ok: boolean; issues: string[]; seconds: number }>;
  epoch: () => Promise<{ epoch: number; stopping: boolean }>;
  run: (intent: H3JoinIntentV1, epoch: number) => Promise<AssemblyJob>;
  wait: (job: AssemblyJob, active: () => boolean) => Promise<AssemblyJob>;
  /** Native FFmpeg stitch with crossfades (`native_movie_stitch`), used only when a transition is a blend. */
  stitch: (request: { clips: string[]; blends: (number | null)[]; trims?: number[] }) => Promise<{ path: string; seconds: number }>;
}
export interface AssemblyJob { id: string; state: string; outputRoot?: string | null; outputs: { filename: string; subfolder: string }[] }
export class AssemblyError extends Error {
  code: 'blocked' | 'failed' | 'cancelled';
  constructor(code: 'blocked' | 'failed' | 'cancelled', message: string) { super(message); this.code = code; }
}
const outputPath = (job: AssemblyJob): string | undefined => {
  const o = job.outputs.find(x => VIDEO.test(x.filename)), root = job.outputRoot;
  if (!o || !root) return undefined;
  const sep = root.includes('\\') ? '\\' : '/';
  return [root.replace(/[\\/]+$/, ''), ...o.subfolder.split(/[\\/]+/).filter(Boolean), o.filename].join(sep);
};
/** `fallback`: why the backend join was not used (the film was stitched natively instead). */
export interface AssemblyResult { job: AssemblyJob; path: string; seconds?: number; expectedSeconds?: number; mismatch: boolean; fallback?: string }

/**
 * Copies each clip into the backend Input folder, asks the pack's own preflight, runs the join and returns the output path. Stops cleanly
 * between steps when `active()` turns false. Throws `AssemblyError` (blocked: nothing was run; failed; cancelled).
 */
export async function assembleMovie(m: MovieManifest, deps: AssembleDeps, active: () => boolean, onStep: (step: 'copy' | 'check' | 'join', n?: number, total?: number) => void = () => undefined): Promise<AssemblyResult> {
  const plan = assemblyPlan(m);
  if (!plan.ok) throw new AssemblyError('blocked', 'Some shots are not ready to be joined.');
  // A music video: every clip is cut to its place in the song, which only the native stitch does.
  const song = songMode(m), cut = !song && plan.clips.some(c => c.trim !== undefined);
  // One LTX clip is the film itself (the Join clips recipe is H3's).
  if ((plan.mixed || song) && plan.clips.length === 1) {
    const { path, seconds } = plan.clips[0];
    return { job: { id: 'stitch', state: 'succeeded', outputs: [] }, path, ...(seconds ? { seconds, expectedSeconds: seconds } : {}), mismatch: false };
  }
  // A blend is a crossfade the Join clips recipe cannot make, and it joins H3 clips only: the film is then stitched natively with FFmpeg.
  if (plan.mixed || song || cut || plan.clips.some(c => c.blend)) {
    if (!active()) throw new AssemblyError('cancelled', 'Stopped.');
    onStep('join');
    let r: { path: string; seconds: number };
    const joined = { clips: plan.clips.map(c => c.path), blends: plan.clips.slice(1).map(c => c.blend ?? null) }, trims = plan.clips.map(c => c.trim!);
    try {
      // A clip a little shorter than recorded cannot be cut to the frame; the film is then joined whole and the music ends a moment earlier.
      r = await deps.stitch({ ...joined, ...(song || cut ? { trims } : {}) }).catch(e => { if (cut && String(e).includes('MOVIE_STITCH_TRIM')) return deps.stitch(joined); throw e; });
    }
    catch (e) { throw new AssemblyError(String(e).includes('BLEND') ? 'blocked' : 'failed', String(e)); }
    if (!active()) throw new AssemblyError('cancelled', 'Stopped.');
    const expected = plan.expectedSeconds;
    return { job: { id: 'stitch', state: 'succeeded', outputs: [] }, path: r.path, seconds: r.seconds, ...(expected !== undefined ? { expectedSeconds: expected } : {}), mismatch: expected !== undefined && Math.abs(r.seconds - expected) > (cut ? 1.1 : 0.25) };
  }
  try { return await backendJoin(plan, deps, active, onStep); }
  catch (e) {
    const err = e instanceof AssemblyError ? e : new AssemblyError('failed', e instanceof Error ? e.message : String(e));
    if (err.code === 'cancelled' || !active()) throw err;
    // The backend join did not make the film: stitch the same clips natively (hard cuts); one clip is the film itself.
    onStep('join');
    let r: { path: string; seconds?: number };
    try { r = plan.clips.length === 1 ? { path: plan.clips[0].path, ...(plan.clips[0].seconds ? { seconds: plan.clips[0].seconds } : {}) } : await deps.stitch({ clips: plan.clips.map(c => c.path), blends: plan.clips.slice(1).map(() => null) }); }
    catch (e2) { throw new AssemblyError(err.code, `${err.message} (The FFmpeg stitch also failed: ${e2 instanceof Error ? e2.message : String(e2)})`); }
    if (!active()) throw new AssemblyError('cancelled', 'Stopped.');
    const expected = plan.expectedSeconds;
    return { job: { id: 'stitch', state: 'succeeded', outputs: [] }, path: r.path, ...(r.seconds !== undefined ? { seconds: r.seconds } : {}), ...(expected !== undefined ? { expectedSeconds: expected } : {}), mismatch: expected !== undefined && r.seconds !== undefined && Math.abs(r.seconds - expected) > 0.25, fallback: err.message };
  }
}
/** The backend Join clips recipe: copy every clip into Input, the pack's preflight, then the `h3-join` job. */
async function backendJoin(plan: Extract<AssemblyPlan, { ok: true }>, deps: AssembleDeps, active: () => boolean, onStep: (step: 'copy' | 'check' | 'join', n?: number, total?: number) => void): Promise<AssemblyResult> {
  const names: string[] = [];
  const stop = () => { if (!active()) throw new AssemblyError('cancelled', 'Stopped.'); };
  for (const [n, clip] of plan.clips.entries()) {
    stop(); onStep('copy', n + 1, plan.clips.length);
    const seen = await deps.inspect(clip.path);
    if (!seen?.sourceId || seen.blockers.length) throw new AssemblyError('blocked', `The clip of “${clip.title || clip.id}” cannot be used (${seen?.blockers.join(', ') || 'missing'}).`);
    names.push(await deps.upload(seen.sourceId));
  }
  stop(); onStep('check');
  const check = await deps.preflight(names);
  if (!check.ok) throw new AssemblyError('blocked', check.issues.join('; ') || 'The join check refused these clips.');
  stop(); onStep('join');
  const { epoch, stopping } = await deps.epoch();
  if (stopping) throw new AssemblyError('cancelled', 'The backend is stopping.');
  const intent: H3JoinIntentV1 = { recipeId: 'h3-join', version: 1, h3: { join: { kind: 'files', files: names.map(filename => ({ filename })), smoothAudioSeams: true } } };
  const started = await deps.run(intent, epoch);
  const done = await deps.wait(started, active);
  if (!active()) throw new AssemblyError('cancelled', 'Stopped.');
  if (done.id !== started.id || done.state !== 'succeeded') throw new AssemblyError('failed', 'The join did not finish.');
  const path = outputPath(done);
  if (!path) throw new AssemblyError('failed', 'The joined film has no readable file.');
  const expected = plan.expectedSeconds;
  return { job: done, path, seconds: check.seconds, ...(expected !== undefined ? { expectedSeconds: expected } : {}), mismatch: expected !== undefined && Math.abs(check.seconds - expected) > 0.25 };
}
/** Records the joined film on the final item. */
export const recordFilm = (m: MovieManifest, r: AssemblyResult): MovieManifest => {
  const final = m.items.find(i => i.id === 'final');
  if (!final) throw new Error('This movie has no final item; plan the story first.');
  return completeItem(m, final.id, { outputId: r.path, jobId: r.job.id, ...(r.seconds ? { seconds: r.seconds } : {}) });
};
