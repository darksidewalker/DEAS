import { invoke, isTauri } from '@tauri-apps/api/core';
import type { CompiledRecipe, DiagnosticImageIntentV1 } from './execution';
import type { H3ClipRefineIntentV1, H3DeropeIntentV1 } from './clipRefine';
import type { H3FaceTracksIntentV1 } from './faceTracks';
import type { H3FaceRefineIntentV1, Sam3MaskIntentV1, Sam3VideoMaskIntentV1 } from './sam3';
import { type MusicIntentV1 } from './musicIntent';
import { type H3Media, type H3JoinIntentV1, type VideoEnhanceIntentV1, type VideoIntentV1 } from './videoIntent';

/** Image recipe, one of the video family recipes or a YuE2 music recipe; all compile natively.
 * TVE enhance jobs (`VideoEnhanceIntentV1`) share the native session: readers check `isVideoEnhanceIntent` before narrowing. */
export type JobIntent = DiagnosticImageIntentV1 | VideoIntentV1 | MusicIntentV1;
export type WorkbenchIntent = JobIntent | VideoEnhanceIntentV1 | Sam3MaskIntentV1 | Sam3VideoMaskIntentV1;
export const isImageIntent = (i: WorkbenchIntent): i is DiagnosticImageIntentV1 => i.recipeId === 'checkpoint-text-to-image-diagnostic';

export interface DiagnosticJobPlan {
  id: string;
  baseUrl: string;
  intent: JobIntent;
  graph: CompiledRecipe['graph'];
  generationReady: false;
}
export type TemporalPreviewData = {revision:number;nodeId:string;width:number;height:number;fps:number} & (
  {video:{previewJobId:string;previewRevision:number};frames?:never} |
  {frames:{src:string;durationMs:number}[];video?:never}
);
export interface JobStatus {
  id: string;
  baseUrl: string;
  promptId: string | null;
  state: 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled' | 'unknown';
  /** `format` is the MIME type the video combine reports (`video/webm`); image savers omit it. */
  outputs: { filename: string; subfolder: string; type: 'output'; format?: string; role?: 'original' | 'processed' | 'mask-preview' }[];
  /** Native-validated intermediate in backend input; not a Media output. */
  transition?: string;
  error: string | null;
  generationReady: false;
  /** Immutable native-held intent, never the workbench's current controls; TVE tab jobs carry the enhance recipe. */
  intent?: WorkbenchIntent;
  /** Native-captured output directory, omitted if its filesystem identity is no longer valid. */
  outputRoot?: string;
  appVersion?: string;
  metadata?: { startedAt: number; generationMs: number | null } | null;
  /** Native-held delete attempt; even an unknown result must not authorize another delete. */
  pendingCancellationAttempted?: true;
  /** A running-interrupt attempt is never retried merely because its result is unknown. */
  interruptCancellationAttempted?: true;
  /** Live sampler steps and latest preview data URL, only while queued/running. */
  progress?: { value: number; max: number };
  /** The sampling pass at work in a multi-pass run; absent outside its samplers. */
  samplingPass?: { pass: number; of: number };
  /** Unit of `progress`: the backend's own steps/frame count, or media milliseconds during a native post stage (issue #92). Omitted for the backend. */
  progressUnit?: 'steps' | 'milliseconds';
  /** Which phase of a running job is still executing: backend execution (`backend`, omitted default) or the native audio stage that follows it (`audio`). */
  phase?: 'backend' | 'audio';
  /** The running native post stage, so the queue and the TVE panel can say what is still working. */
  postStage?: { kind: 'audio'; mode?: string; profile?: string; device?: string | null };
  preview?: string;
  temporalPreview?: TemporalPreviewData;
}
async function native<T>(command: string, args: Record<string, unknown>): Promise<T> {
  if (!isTauri()) throw new Error('Native job execution requires the DEAS desktop app.');
  try { return await invoke<T>(command, args); }
  catch (error) {
    if (error && typeof error === 'object' && 'message' in error) {
      const detail = error as { code?: unknown; message: unknown };
      throw new Error(`${detail.code ? `${String(detail.code)}: ` : ''}${String(detail.message)}`);
    }
    throw error;
  }
}
/** Native-held Studio session; oldest job first, independent of the diagnostic slot. */
export interface WorkbenchSnapshot { jobs: JobStatus[]; preparing: number; capacity: number; stopAvailable: boolean; admissionEpoch: number; stopping: boolean; autoRefining?: boolean; /** Frontend Run IPC still awaiting a reply; not a native reservation count. */ frontendAdmitting?: boolean }
export interface WorkbenchStopResult extends WorkbenchSnapshot { outcome: 'empty'|'settled'|'partial'; discarded: number; issues: {jobId:string;error:string}[] }
const pendingWorkbenchRuns = new Map<number, number>();
let pendingWorkbenchStop: Promise<WorkbenchStopResult> | undefined;
export function runWorkbenchJob(baseUrl: string, intent: Sam3VideoMaskIntentV1, admissionEpoch: number): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: Sam3MaskIntentV1, admissionEpoch: number): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: VideoIntentV1, admissionEpoch: number): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: VideoEnhanceIntentV1, admissionEpoch: number, ticket?: string): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: H3JoinIntentV1, admissionEpoch: number): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: H3FaceRefineIntentV1, admissionEpoch: number): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: H3ClipRefineIntentV1 | H3DeropeIntentV1 | H3FaceTracksIntentV1, admissionEpoch: number): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: JobIntent, admissionEpoch: number): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: DiagnosticImageIntentV1, admissionEpoch: number): Promise<JobStatus>;
export function runWorkbenchJob(baseUrl: string, intent: WorkbenchIntent | H3JoinIntentV1 | H3FaceRefineIntentV1 | H3ClipRefineIntentV1 | H3DeropeIntentV1 | H3FaceTracksIntentV1, admissionEpoch: number, ticket?: string): Promise<JobStatus> {
  if (!baseUrl.trim()) return Promise.reject(new Error('An explicit backend endpoint is required.'));
  if (pendingWorkbenchStop) return Promise.reject(new Error('Workbench Stop is in progress.'));
  pendingWorkbenchRuns.set(admissionEpoch, (pendingWorkbenchRuns.get(admissionEpoch) ?? 0) + 1);
  return native<JobStatus>('native_workbench_run', { baseUrl, intent, confirmed: true, admissionEpoch, ...(ticket ? { ticket } : {}) }).finally(() => { const left = (pendingWorkbenchRuns.get(admissionEpoch) ?? 1) - 1; if (left) pendingWorkbenchRuns.set(admissionEpoch, left); else pendingWorkbenchRuns.delete(admissionEpoch); });
}
/** Ends a Run that still waits for its turn (`ticket` = the one it was started with); false when it already has a job to stop. */
export const withdrawWorkbenchRun = (ticket: string) => native<boolean>('native_workbench_withdraw', { ticket });
export interface AutoRefineSettings {checkpoint:string;targets:string[];denoise:number;margin:number;maskBlur:number;threshold:number}
export interface RefineMask {name:string;png:number[]}
export interface AutoRefineResult {job:JobStatus|null;skipped:number}
/** Native owns all serial passes and the Stop fence, even if this IPC waiter disappears. */
export async function autoRefine(baseUrl:string,intent:DiagnosticImageIntentV1,settings:AutoRefineSettings,admissionEpoch:number,sourceJobId:string|null=null,masks:RefineMask[]=[]):Promise<AutoRefineResult>{
 if(pendingWorkbenchStop)throw new Error('Workbench Stop is in progress.');
 const value=await native<AutoRefineResult>('native_auto_refine',{baseUrl,intent,settings,sourceJobId,masks,confirmed:true,admissionEpoch});
 if(!value||!Number.isSafeInteger(value.skipped)||value.skipped<0||(value.job!==null&&(!value.job||typeof value.job.id!=='string'||value.job.state!=='succeeded'||!Array.isArray(value.job.outputs))))throw new Error('Invalid native auto-refine result.');
 return value;
}
export function stopWorkbench(): Promise<WorkbenchStopResult> {
  if (!pendingWorkbenchStop) pendingWorkbenchStop = native<WorkbenchStopResult>('native_workbench_stop', {confirmed:true}).finally(() => { pendingWorkbenchStop = undefined; });
  return pendingWorkbenchStop;
}
/** True while a diagnostic or Workbench generation is queued/running: a backend restart would kill it. */
export async function generationActive(): Promise<boolean> {
  const busy = (state?: string) => state === 'queued' || state === 'running';
  const [job, bench] = await Promise.all([invoke<{ state?: string } | null>('native_job_current'), invoke<WorkbenchSnapshot | null>('native_workbench_current')]);
  return busy(job?.state) || !!bench?.autoRefining || !!bench?.jobs?.some(j => busy(j.state));
}
/** Stops one generation: deletes it from the backend queue or interrupts it while running. */
export async function stopWorkbenchJob(job: JobStatus): Promise<JobStatus> {
  const command = job.state === 'running' ? 'native_workbench_interrupt_running' : 'native_workbench_cancel_pending';
  for (let attempt = 0; ; attempt++) {
    try { return await native<JobStatus>(command, { jobId: job.id, confirmed: true }); }
    // shortcut: native refuses (without mutating) while a status poll holds the job; retry ~5 s, move the wait native if polls get slower.
    catch (e) { if (attempt >= 20 || !String(e instanceof Error ? e.message : e).includes('busy; no cancellation sent')) throw e; await new Promise(r => setTimeout(r, 250)); }
  }
}
async function observeWorkbench(command: string): Promise<WorkbenchSnapshot> {
  const admitting = [...pendingWorkbenchRuns.keys()];
  const stopping = !!pendingWorkbenchStop;
  const snapshot = await native<WorkbenchSnapshot>(command, {});
  // A reply settling during this read cannot make its earlier idle snapshot authoritative.
  return { ...snapshot, stopping: snapshot.stopping || stopping || !!pendingWorkbenchStop, frontendAdmitting: [...admitting, ...pendingWorkbenchRuns.keys()].some(epoch => epoch >= snapshot.admissionEpoch) };
}
export const readCurrentWorkbench = (): Promise<WorkbenchSnapshot> => observeWorkbench('native_workbench_current');
export const pollWorkbench = (): Promise<WorkbenchSnapshot> => observeWorkbench('native_workbench_poll');
/** One missed answer reads `unknown` while the job goes on (issue #84), so a waiter ends on it only
 * after this many reads in a row; a backend that is gone for good never answers again. */
export const UNKNOWN_READS=60;
/** Observe an explicitly submitted editor selection; never retry an uncertain submission. */
export async function waitForWorkbenchJob(job:JobStatus,active:()=>boolean):Promise<JobStatus>{
 let unknown=job.state==='unknown'?UNKNOWN_READS:0;
 while(active()){
  if(job.state==='succeeded')return job;
  if(job.state==='failed'||job.state==='cancelled'||unknown>=UNKNOWN_READS)throw Object.assign(new Error(job.error||`SAM selection ${job.state}`),{jobState:job.state,jobId:job.id});
  await new Promise(resolve=>setTimeout(resolve,500));
  if(!active())break;
  const next=await pollWorkbench();const found=next.jobs.find(j=>j.id===job.id);
  if(!found)throw new Error('SAM selection job is no longer retained.');job=found;unknown=job.state==='unknown'?unknown+1:0;
 }
 throw new Error('SAM selection cancelled.');
}
// Overloads: the image signature stays last so `Parameters<>` in existing tests still resolve to the image intent.
export function prepareDiagnosticJob(baseUrl: string, intent: VideoIntentV1): Promise<DiagnosticJobPlan>;
export function prepareDiagnosticJob(baseUrl: string, intent: DiagnosticImageIntentV1): Promise<DiagnosticJobPlan>;
export function prepareDiagnosticJob(baseUrl: string, intent: JobIntent): Promise<DiagnosticJobPlan> {
  if (!baseUrl.trim()) return Promise.reject(new Error('An explicit backend endpoint is required.'));
  return native('native_job_prepare', { baseUrl, intent });
}
/** Per-run PNG (mask, flattened layer, edited composite) → backend temp folder; returns `deas-masks/<uuid>.png [temp]`. `input` keeps it in the input folder for readers that resolve input-relative names only (the H3 Director timeline). */
export const uploadMask = (baseUrl: string, png: Uint8Array, input = false): Promise<string> => native('native_mask_upload', { baseUrl, png: Array.from(png), ...(input ? { input } : {}) });
/** Reference image (PNG/JPEG/WebP on disk) → backend input folder; returns its `deas-inputs/<uuid>.<ext>` name for H3 Director references. */
export const uploadInput = (baseUrl: string, path: string): Promise<string> => native('native_input_upload', { baseUrl, path });
/** Local ffprobe preflight of a music cover source: an audio stream must exist and the PCM core `LoadAudio` decodes stays bounded. */
export interface MusicSourceCheck { seconds:number; sampleRate:number; channels:number; pcmBytes:number }
export const checkMusicSource = (path: string): Promise<MusicSourceCheck> => native('native_music_source_check', { path });
export interface H3PreparedVideo { sourceId:string; filename:string; sha256:string; width:number; height:number; fps:number; seconds:number; hasAudio:boolean }
export interface H3ImportedVideo { sourceId:string; width:number; height:number; modeFamily:'fl2va'|'ref2va' }
export const prepareH3Video=(baseUrl:string,filename:string):Promise<H3PreparedVideo>=>native('native_h3_video_prepare',{baseUrl,filename});
export interface H3Clip { importedVideo?:H3ImportedVideo; clipId: string; parent: string | null; frames: number | null; completed: number; /** The checkpoint's own continuity family (`mode_family` in the node pack's clip metadata). */ modeFamily?: 'fl2va' | 'ref2va'; /** Draft size and the text it was made with. */ width?: number; height?: number; prompt?: string; /** Size of the saved draft on disk. */ bytes?: number; /** `startFrame`/`frames`: which part of the clip's timeline the file holds (a *New segment only* export is just what was added). */ export: { filename: string; subfolder: string; type: string; startFrame?: number; frames?: number } | null }
/** Read-only DaSiWa continuity session listing (clips newest first). */
/** One DaSiWa RefMod library entry (`models/refmods`), read-only. */
export interface RefModEntry { name: string; kinds: ('image' | 'video' | 'audio')[]; description: string; /** What it was saved for; a *motion* video is a movement (a Mimic, for example). */ concept?: RefModConcept }
export const readRefMods = (baseUrl: string): Promise<RefModEntry[]> => native('native_h3_refmods', { baseUrl });
/** Director *Create RefMod*: an isolated `DaSiWaH3RefModExport` prompt, not a Workbench job. Files are this app's uploads (`deas-inputs/…`). */
export type RefModConcept = 'generic' | 'identity' | 'style' | 'motion' | 'audio';
/** Short edge pictures are scaled down to; absent = up to 2048 px. */
export type RefModPictureSize = '1536' | '1024';
export interface RefModCreateRequest { name: string; description: string; conceptType: RefModConcept; pictureSize?: RefModPictureSize; media: (H3Media & { description?: string })[]; refmods: string[]; vae?: string; audioVae?: string }
export interface RefModCreated { name: string; members: number; counts: { image: number; video: number; audio: number }; warnings: string[] }
export type RefModExportState = { state: 'queued' | 'running' | 'cancelled' | 'missing' } | { state: 'done'; result: RefModCreated } | { state: 'failed'; error: string };
export const submitRefMod = (baseUrl: string, request: RefModCreateRequest, modelsDir?: string): Promise<{ promptId: string }> => native('native_h3_refmod_submit', { baseUrl, request, modelsDir });
export const refModStatus = (baseUrl: string, promptId: string): Promise<RefModExportState> => native('native_h3_refmod_status', { baseUrl, promptId });
/** One member of a saved RefMod, read from its header. `output` is what it decodes to: a `stack` video member holds separate pictures. `sound` is the audio member stored with this clip. */
export interface RefModMember { index: number; kind: RefModFile['media']; output: RefModFile['media']; description: string; width?: number; height?: number; frames?: number; pictures?: number; seconds?: number; sound?: number; problem?: 'layout' | 'too-large' }
export interface RefModContents { name: string; /** File identity: a decode refuses a RefMod that changed since. */ identity: string; description: string; members: RefModMember[] }
export interface RefModFile { path: string; name: string; media: 'image' | 'video' | 'audio' }
export type RefModDecodeState = { state: 'queued' | 'running' | 'cancelled' | 'missing' } | { state: 'done'; files: RefModFile[] } | { state: 'failed'; error: string };
export const readRefModContents = (baseUrl: string, name: string): Promise<RefModContents> => native('native_h3_refmod_contents', { baseUrl, name });
export const decodeRefMod = (baseUrl: string, request: { name: string; identity: string; member: number; vae?: string; audioVae?: string }, modelsDir?: string): Promise<{ promptId: string }> => native('native_h3_refmod_decode', { baseUrl, request, modelsDir });
export const refModDecodeStatus = (baseUrl: string, promptId: string): Promise<RefModDecodeState> => native('native_h3_refmod_decode_status', { baseUrl, promptId });
/** Copies one decoded file into the output folder (never overwriting); returns its path. */
export const keepRefModFile = (promptId: string, index: number, name?: string): Promise<string> => native('native_h3_refmod_keep', { promptId, index, ...(name ? { name } : {}) });
export const cancelRefMod = (baseUrl: string, promptId: string): Promise<{ cancelled: 'queued' | 'running' | 'none' }> => native('native_h3_refmod_cancel', { baseUrl, promptId });

/** One dial-creation request (owner minimal set: the maker node's user-facing inputs). */
export interface DialMakeRequest { model: string; pairs: string; name?: string; subjects?: string; inject?: string; debias?: boolean; nuisance_dims?: number; folder?: string }
export interface DialMakeState { state: 'idle' | 'queued' | 'running' | 'done' | 'failed' | 'cancelled' | 'missing'; error?: string; name?: string; saved?: boolean }
export const submitDialMake = (baseUrl: string, request: DialMakeRequest, modelsDir?: string): Promise<{ promptId: string }> => native('native_dial_make_submit', { baseUrl, request, modelsDir });
export const dialMakeStatus = (baseUrl: string, promptId: string): Promise<DialMakeState> => native('native_dial_make_status', { baseUrl, promptId });
export const readDialMakeModels = (baseUrl: string, modelsDir?: string): Promise<{ models: string[] }> => native('native_dial_make_models', { baseUrl, modelsDir });
export const readLtxSession = (baseUrl: string, session: string): Promise<{ latestId: string | null; clips: H3Clip[] }> => native('native_ltx_session', { baseUrl, session });
export const readH3Session = (baseUrl: string, session: string): Promise<{ latestId: string | null; clips: H3Clip[] }> => native('native_h3_session', { baseUrl, session });
/** Removes one kept draft (never a clip of a Continuity session). */
export const deleteH3Draft = (clipId: string): Promise<void> => native('native_h3_draft_delete', { clipId });
export const submitDiagnosticJob = (planId: string): Promise<JobStatus> => native('native_job_submit', { planId, confirmed: true });
export const readDiagnosticJobStatus = (jobId: string): Promise<JobStatus> => native('native_job_status', { jobId });
export const readCurrentDiagnosticJob = (): Promise<JobStatus | null> => native('native_job_current', {});
export interface JobOutput {
  jobId: string; index: number; mimeType: 'image/png' | 'audio/flac'; /** 0×0 for audio. */ width: number; height: number; sha256: string; bytes: number[];
}
export interface JobExport { path: string; sha256: string; size: number }
export async function loadDiagnosticJobOutput(jobId: string, index: number): Promise<JobOutput> {
  const value = await native<JobOutput>('native_job_output', { jobId, index });
  const audio = value?.mimeType === 'audio/flac';
  if (!value || value.jobId !== jobId || value.index !== index || (value.mimeType !== 'image/png' && !audio)
    || (audio ? value.width !== 0 || value.height !== 0
      : !Number.isInteger(value.width) || value.width <= 0 || value.width > 8192
      || !Number.isInteger(value.height) || value.height <= 0 || value.height > 8192
      || value.width * value.height > 16_777_216)
    || typeof value.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(value.sha256)
    || !Array.isArray(value.bytes) || value.bytes.length === 0 || value.bytes.length > 144 * 1024 * 1024) {
    throw new Error('Invalid native output.');
  }
  for (const byte of value.bytes) {
    if (!Number.isInteger(byte) || byte < 0 || byte > 255) throw new Error('Invalid native output.');
  }
  return value;
}
export const exportDiagnosticJobOutput = (jobId: string, index: number, title: string): Promise<JobExport | null> => native('native_job_export', { jobId, index, title });
