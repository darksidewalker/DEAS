import { invoke } from '@tauri-apps/api/core';
import { discoverLlmModels, generateLlm, llmCancelled, type LlmConfig, type LlmModel, type LlmModelRef, type LlmRequest } from './llm';
import type { MovieManifest, SegmentLimits } from './movieManifest';
import { parseRevision, reviseRequest, type RevisionCheck } from './movieOutlineRevise';
import { musicRequest, parseMusicAnswer, plannerRequest, type MusicCheck, type PlanMode } from './movieStory';
import { answerTokens, inputChars, outlineMusicRequest, outlineRequest, parseOutline, parseReview, parseScene, reviewRequest, sceneRequest, textSize, type ContinuityIssue, type Outline, type OutlineCheck, type SceneCheck, type SceneContext, type WrittenScene } from './moviePlanSteps';

/** Answer budgets of the stepped planner: the outline holds short beats only, the music its style and lyrics. */
const OUTLINE_TOKENS = 4095, MUSIC_TOKENS = 2048;
/** Request characters the outline / music step may use with this context window. */
export const outlineBudget = (context: number) => inputChars(context, answerTokens(context, OUTLINE_TOKENS));
export const musicBudget = (context: number) => inputChars(context, answerTokens(context, MUSIC_TOKENS));
export type MovieNotice = 'plan-remote' | 'plan-failed' | 'plan-invalid' | 'plan-applied' | 'join-blocked' | 'join-failed' | 'join-done' | 'join-cancelled' | 'join-fallback' | 'submission-stale';
const note = (operation: MovieNotice) => void invoke('native_logs_movie_notice', { operation }).catch(() => undefined);
export const logMovieNotice = note;

/** One planner request; a failure is logged, a cancelled one (`requestId`, `cancelLlm`) is not a failure. */
async function ask(root: string, request: LlmRequest, requestId?: string): Promise<string> {
  try { return (await generateLlm(root, request, requestId)).text; }
  catch (e) { if (!llmCancelled(e)) note('plan-failed'); throw e; }
}

export const loopbackHost = (host: string) => /^(localhost|127\.\d+\.\d+\.\d+|\[?::1\]?)$/i.test(host);
/** Where a request with this model goes: `host` is set (and `remote` true) only for an external server that is not on this machine. Never reads the key. */
export async function plannerDestination(root: string, model: LlmModelRef): Promise<{ remote: boolean; host: string }> {
  if (model.provider === 'local') return { remote: false, host: '' };
  const config = await invoke<LlmConfig>('native_llm_read', { root });
  let host = '';
  try { host = new URL(config.baseUrl).host; } catch { host = ''; }
  const bare = host.replace(/:\d+$/, '');
  return { remote: !loopbackHost(bare), host: host || config.baseUrl };
}
export const listPlannerModels = async (root: string): Promise<LlmModel[]> => (await discoverLlmModels(root)).models;
/** Size of what would be sent, for the disclosure and the length bound. */
export function plannerPayload(m: MovieManifest, limits: SegmentLimits, mode: PlanMode = 'suggest') {
  const r = plannerRequest(m, limits, mode);
  return { ...r, chars: r.system.length + r.user.length };
}
const tooMany = (w: string) => w.startsWith('The planner made ');
/** Step 1 of the stepped planner: the outline (bible, cast sheet, one beat per scene), sized for `context`. */
export async function requestOutline(root: string, model: LlmModelRef, m: MovieManifest, limits: SegmentLimits, mode: PlanMode, context: number, requestId?: string): Promise<OutlineCheck> {
  const r = outlineRequest(m, limits, mode);
  let check: OutlineCheck = { errors: [], warnings: [] };
  // An unusable outline is asked once more with what was wrong (small models sometimes break the JSON or a rule), and so is one with more
  // scenes than the length needs; that one is kept in case the second answer is no better.
  let kept: OutlineCheck | undefined;
  for (let attempt = 0; attempt < 2; attempt++) {
    const prompt = attempt === 0 ? r.user : `${r.user}\n\nYour previous answer could not be used: ${kept ? kept.warnings.find(tooMany) : check.errors.slice(0, 6).join(' ')} Answer again with the JSON object only.`;
    const text = await ask(root, { model: { id: model.id, provider: model.provider }, system: r.system, prompt, maxTokens: answerTokens(context, OUTLINE_TOKENS), temperature: 0.4, contextTokens: context, json: true }, requestId);
    check = parseOutline(text, m, limits, mode);
    if (check.outline && (attempt > 0 || !check.warnings.some(tooMany))) return check;
    if (check.outline) kept = check;
  }
  if (kept) return kept;
  note('plan-invalid');
  return check;
}
/** The outline changed by an instruction, checked but not taken: a proposal for the person. An unusable answer is asked once more, like the outline. */
export async function requestRevision(root: string, model: LlmModelRef, m: MovieManifest, o: Outline, limits: SegmentLimits, mode: PlanMode, instruction: string, context: number, requestId?: string): Promise<RevisionCheck> {
  const r = reviseRequest(m, o, limits, mode, instruction);
  let check: RevisionCheck = { errors: [] };
  for (let attempt = 0; attempt < 2; attempt++) {
    const prompt = attempt === 0 ? r.user : `${r.user}\n\nYour previous answer could not be used: ${check.errors.slice(0, 6).join(' ')} Answer again with the JSON object only.`;
    const text = await ask(root, { model: { id: model.id, provider: model.provider }, system: r.system, prompt, maxTokens: answerTokens(context, OUTLINE_TOKENS), temperature: 0.4, contextTokens: context, json: true }, requestId);
    check = parseRevision(text, o, m, limits, mode);
    if (check.revision) return check;
  }
  note('plan-invalid');
  return check;
}
/** Step 2: one scene in full. An unusable answer is asked once more (with what was wrong) before it counts as failed. */
export async function requestScene(root: string, model: LlmModelRef, c: SceneContext, context: number, requestId?: string): Promise<SceneCheck> {
  const r = sceneRequest(c, context);
  let last: SceneCheck = { errors: [] };
  for (let attempt = 0; attempt < 2; attempt++) {
    const prompt = attempt === 0 ? r.user : `${r.user}\n\nYour previous answer could not be used: ${last.errors.join(' ')} Answer again with the JSON object only.`;
    const text = await ask(root, { model: { id: model.id, provider: model.provider }, system: r.system, prompt, maxTokens: r.maxTokens, temperature: 0.5, contextTokens: context, json: true }, requestId);
    last = parseScene(text, r.promptMax);
    if (last.scene) return last;
  }
  note('plan-invalid');
  return last;
}
/** Step 3: one continuity review over scenes `from`..`to`; an unusable answer yields no issues and the reason (the plan still goes on). */
export async function requestReview(root: string, model: LlmModelRef, o: Outline, written: readonly (WrittenScene | null)[], from: number, to: number, context: number, requestId?: string): Promise<{ issues: ContinuityIssue[]; errors: string[] }> {
  const r = reviewRequest(o, written, from, to);
  const text = await ask(root, { model: { id: model.id, provider: model.provider }, system: r.system, prompt: r.user, maxTokens: answerTokens(context, r.maxTokens), temperature: 0.2, contextTokens: context, json: true }, requestId);
  const res = parseReview(text, from, to);
  if (res.errors.length) note('plan-invalid');
  return res;
}
/** Step 4: the music of a stepped plan (style, tempo and — when asked for — lyrics following the scenes). */
export async function requestOutlineMusic(root: string, model: LlmModelRef, m: MovieManifest, o: Outline, context: number, requestId?: string): Promise<MusicCheck> {
  const r = outlineMusicRequest(m, o);
  const text = await ask(root, { model: { id: model.id, provider: model.provider }, system: r.system, prompt: r.user, maxTokens: answerTokens(context, MUSIC_TOKENS), temperature: 0.6, contextTokens: context, json: true }, requestId);
  const check = parseMusicAnswer(text, m);
  if (!check.music) note('plan-invalid');
  return check;
}
/** Size of the music-only request, for the disclosure and the length bound. */
export function musicPayload(m: MovieManifest) {
  const r = musicRequest(m);
  return { ...r, chars: r.system.length + r.user.length, size: textSize(r.system) + textSize(r.user) };
}
/** One explicit completion for the music only (style, tempo and — when asked for — lyrics), parsed and validated. */
export async function requestMusic(root: string, model: LlmModelRef, m: MovieManifest, context?: number, requestId?: string): Promise<MusicCheck> {
  const r = musicRequest(m);
  const text = await ask(root, { model: { id: model.id, provider: model.provider }, system: r.system, prompt: r.user, maxTokens: context ? answerTokens(context, MUSIC_TOKENS) : 2048, temperature: 0.6, ...(context ? { contextTokens: context } : {}), json: true }, requestId);
  const check = parseMusicAnswer(text, m);
  if (!check.music) note('plan-invalid');
  return check;
}
