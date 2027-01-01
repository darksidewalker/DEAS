import { aspects } from './resolution';
import { invoke } from '@tauri-apps/api/core';
import { applyRefPrefill, refPrefill } from './h3Prompt';
import { modelsForFamilies, type WizardHandoff, type WizardModel } from './wizards';

/**
 * Mimics (PLAN V-21): a movement out of a video, without the look. `clay` shades only what the camera saw (people who touch), `body`
 * rebuilds each person as a 3D body, `all` shades everything that is not background without recognising anybody. The file is a RefMod with the concept *motion*; the node pack makes it, DEAS only asks for it.
 */
export type MimicStyle = 'clay' | 'body' | 'all';
export type MimicSize = 'Full' | 'Light';
/** Clay and all: `fine` shows faces, hands and folds, so front and back stay apart; `smooth` keeps less of the look. */
export type MimicDetail = 'fine' | 'smooth';
export type MimicModel = 'body' | 'surface' | 'people' | 'cutout';
/** Nodes the running backend lacks, and the model files as it lists them (null = not installed). */
export interface MimicCheck { nodes: string[]; models: Record<MimicModel, string | null>; files: Record<MimicModel, string> }
export const MIMIC_MIN = 0.5, MIMIC_MAX = 15;
/** A person or object to follow, or with `all` a thing to leave out or to keep, marked on the first frame of the part. Dots are fractions of the picture; 1 lies on it, 0 does not belong to it. */
export interface MimicMark { id: number; name: string; kind: MimicMarkKind; points: [number, number, 0 | 1][] }
export type MimicMarkKind = 'person' | 'object' | 'remove' | 'keep';
export const markKinds = (style: MimicStyle): [MimicMarkKind, MimicMarkKind] => style === 'all' ? ['remove', 'keep'] : ['person', 'object'];
/** What the node pack and the native side get. */
export type MimicSelection = Pick<MimicMark, 'kind' | 'points'>[];
/** Marks that say something; an entry without a dot is not followed. */
export const usedMarks = (marks: readonly MimicMark[]) => marks.filter(m => m.points.some(p => p[2]));
export const markSelection = (marks: readonly MimicMark[]): MimicSelection => usedMarks(marks).map(({ kind, points }) => ({ kind, points }));
/** Colours of the marks (`MARK_COLOURS` in the node pack's preview). */
export const mimicColours = ['#29a6ff', '#ff8c1a', '#59d959', '#f259cc'];
export const MIMIC_DOTS = 16;
/** More greys could not be told apart by name. */
export const MIMIC_MARKS = 4;
/** How the figures come out, in the order of the marks (`SHADES` and the 3D body render of the node pack). */
export const mimicGreys: Record<MimicStyle, string[]> = { clay: ['#8e8e8e', '#444444', '#696969', '#b2b2b2'], body: ['#7d828f', '#9da1ab', '#b6b9c0', '#c8cacf'], all: [] };

export const checkMimic = (baseUrl: string) => invoke<MimicCheck>('native_mimic_check', { baseUrl });
export const makeFigures = (baseUrl: string, request: { path: string; start: number; seconds: number; people: number; style: MimicStyle; marks: MimicSelection; detail: MimicDetail }) =>
  invoke<{ promptId: string; frames: number; seconds: number }>('native_mimic_figures', { baseUrl, request });
/** Shows what the dots on this picture select; the result is one picture of the RefMod queue. */
export const showMarks = (baseUrl: string, frame: string, marks: MimicSelection, style: MimicStyle) => invoke<{ promptId: string }>('native_mimic_marks', { baseUrl, frame, marks, style });
/** Who or what moves, which parts of it and how, as a vision model saw it; `summary` is the text for the Mimic. */
export interface MimicMovement { movers: { name: string; parts: string[]; movement: string }[]; summary: string }
/** Stopped with `cancelDescribe(requestId)`. `painted` shows the marks in colour and is needed with `names`. */
export const describeMovement = (request: { root: string; model: string; path: string; start: number; seconds: number; names: string[]; painted?: string; requestId: string }) =>
  invoke<MimicMovement>('native_mimic_describe', request);
export const saveMimic = (baseUrl: string, request: { figures: string; name: string; movement: string; size: MimicSize; people: number; style: MimicStyle; who?: string[] }, modelsDir?: string) =>
  invoke<{ promptId: string }>('native_mimic_save', { baseUrl, request, modelsDir });

/** Where the models come from: publisher repository, folder and licence, for the download with its own review step. */
export const mimicModels: Record<MimicModel, { name: string; repo: string; target: string; license: string }> = {
  body: { name: 'SAM 3D Body', repo: 'Comfy-Org/sam-3d-body', target: 'detection', license: 'SAM License' },
  surface: { name: 'MoGe 2', repo: 'Comfy-Org/MoGe', target: 'geometry_estimation', license: 'MIT' },
  people: { name: 'SAM 3.1', repo: 'Comfy-Org/sam3.1', target: 'checkpoints', license: 'SAM License' },
  cutout: { name: 'BiRefNet', repo: 'Comfy-Org/BiRefNet', target: 'background_removal', license: 'MIT' },
};
export const modelsFor = (style: MimicStyle, marked = false): MimicModel[] => style === 'all' ? ['cutout', 'surface', ...(marked ? ['people' as const] : [])] : ['people', style === 'clay' ? 'surface' : 'body'];
/** Reference tokens of 5 s of a 16:9 clip, in thousands (measured sizes 640 and 448). */
export const mimicTokens: Record<MimicSize, number> = { Full: 8.1, Light: 4.1 };
export const validMimicName = (name: string) => /^[\p{L}\p{N} \-_.()]{1,100}$/u.test(name) && name === name.trim() && !/^\.|\.$/.test(name);
/** The part [start, start + seconds] inside a clip of this length. */
export function mimicPart(duration: number, start: number, seconds: number): { start: number; seconds: number } {
  const length = Math.min(MIMIC_MAX, duration, Math.max(MIMIC_MIN, seconds || 0));
  return { start: Math.round(Math.max(0, Math.min(start || 0, duration - length)) * 100) / 100, seconds: Math.round(length * 100) / 100 };
}
/** A typed start stays where it is; a part that would reach past the end gets shorter instead. */
export function mimicPartFrom(duration: number, start: number, seconds: number): { start: number; seconds: number } {
  const from = Math.max(0, Math.min(start || 0, duration - MIMIC_MIN));
  return mimicPart(duration, from, Math.min(seconds, duration - from));
}
/** Generate's aspect choice nearest to the clip: in another shape the movement would be cut off or reframed. */
export function mimicAspect(width: number, height: number): string {
  const wanted = Math.log(width / height), off = (a: string) => { const [w, h] = a.split(':').map(Number); return Math.abs(Math.log(w / h) - wanted); };
  return aspects.filter(a => a.includes(':')).reduce((best, a) => off(a) < off(best) ? a : best);
}
/** Error codes of the native side as locale keys; other texts are shown as they are. */
export const mimicError = (e: unknown): { key?: string; text: string; n?: string } => {
  const text = e instanceof Error ? e.message : String(e), code = /^MIMIC_([A-Z]+)\b/.exec(text)?.[1];
  const mark = /Nothing was found at mark (\d)/i.exec(text)?.[1];
  if (mark) return { key: 'mimic.error.mark', text, n: mark };
  if (/Nobody was found/i.test(text)) return { key: 'mimic.error.nobody', text };
  if (/cannot see pictures|cannot read pictures/i.test(text)) return { key: 'mimic.error.blind', text };
  if (/Nothing stands out/i.test(text)) return { key: 'mimic.error.nothing', text };
  if (/already exists/i.test(text)) return { key: 'mimic.error.exists', text };
  if (/FFmpeg is not installed/i.test(text)) return { key: 'mimic.error.ffmpeg', text };
  if (/own running backend/i.test(text)) return { key: 'mimic.backend', text };
  return code && ['FFMPEG', 'READ', 'SHORT', 'NODES', 'MODEL', 'NAME', 'VAE', 'GONE', 'ANSWER'].includes(code) ? { key: `mimic.error.${code.toLowerCase()}`, text } : { text };
};

/** MiniMax H3 models that take references, quick ones first. */
export const mimicVideoModels = (models: readonly WizardModel[]) =>
  modelsForFamilies(['minimax-h3'], models).filter(m => !/fl2va/i.test(m.name)).sort((a, b) => Number(/ref2v/i.test(b.name)) - Number(/ref2v/i.test(a.name)));
/** A Generate draft with the Mimic as its only reference and the prompt structure that takes the movement and leaves the look. */
export function mimicHandoff(name: string, description: string, seconds: number, model: WizardModel, clip?: { width: number; height: number }): Omit<WizardHandoff, 'n'> {
  return { wizard: 'mimic', strategy: 'mimic', pipeline: 'ref2v', source: 'movie', model: { name: model.name, path: model.path }, seconds: Math.max(2, Math.round(seconds * 10) / 10),
    ...(clip ? { aspect: mimicAspect(clip.width, clip.height) } : {}),
    refmods: [{ name, strength: 1, description, kinds: ['video'], forgeRole: 'motion' }],
    positive: applyRefPrefill('', refPrefill([], [{ slot: 1, kinds: ['video'], description, motion: true }])!) };
}
