import type { DeropeBlock, H3LatentUpscale, H3RegenerateUpscale, VideoIntentV1, VideoPost } from './videoIntent';
import type { H3FaceRefineBlock } from './sam3';
import type { H3Clip } from './jobs';

/**
 * Refine a saved clip (native `jobs_clip_refine.rs`, issue #96): a finished H3 checkpoint runs through the finishes of Post-Processing
 * without being sampled again. The checkpoint is only read, so each pass starts from the same draft.
 */
export interface H3ClipRefineIntentV1 {
  readonly nameStages?: readonly import('./outputNaming').NamingStage[];
  recipeId: 'h3-clip-refine';
  version: 1;
  family: 'minimax-h3';
  model: string; textEncoder: string; vae: string; audioVae: string;
  session: string; clipId: string;
  /** The chosen clip's own size and cumulative length: the backend refuses a checkpoint that is not exactly this. */
  width: number; height: number; frames: number;
  /** The saved size when Generate's exact size belongs to this clip's canvas. */ exactSize?: { width: number; height: number };
  prompt: string;
  seed: number; steps: number; sampler: string; scheduler: string; shiftVideo: number; shiftAudio: number;
  /** At least one of these three. */
  latentUpscale?: H3LatentUpscale | H3RegenerateUpscale;
  faceRefine?: H3FaceRefineBlock;
  videoPost?: VideoPost;
  /** Reference pictures for a clip made with references, in `<Picture N>` order (uploaded names). */
  references?: string[];
  loras?: VideoIntentV1['loras'];
  options?: VideoIntentV1['options'];
  outputPrefix: string;
  output?: VideoIntentV1['output'];
}
/** De-rope of an existing H3 video (native `jobs_derope.rs`): 24 fps, edges in steps of 32 px, at most 15 s. */
export interface H3DeropeIntentV1 {
  recipeId: 'h3-derope';
  version: 1;
  family: 'minimax-h3';
  model: string; textEncoder: string; vae: string; audioVae: string;
  sourceVideo: string;
  prompt: string;
  seed: number; sampler: string; scheduler: string; shiftVideo: number; shiftAudio: number;
  derope: DeropeBlock;
  loras?: VideoIntentV1['loras'];
  options?: VideoIntentV1['options'];
  outputPrefix: string;
  output?: VideoIntentV1['output'];
}
export const deropeSourceNode = 'DEAS_H3SourceClip';
/** The session *Keep a draft* saves ordinary clips under, apart from every Continuity session. */
export const DRAFT_SESSION = 'deas-drafts';
/** DEAS's reader for a saved clip (`deas_h3_stream_video.py`) and the streaming saver every pass uses. */
export const clipRefineNodes = ['DEAS_H3ClipLoad', 'DEAS_H3StreamVideoSave'] as const;
export type RefinableClip = H3Clip & { frames: number; width: number; height: number };
/** A listed clip that can be refined: its size is on H3's 32-pixel grid and its length on 17k + 5 (`jobs_clip_refine::valid`). */
export const isRefinable = (c: H3Clip): c is RefinableClip =>
  [c.width, c.height].every(n => typeof n === 'number' && Number.isInteger(n) && n >= 32 && n <= 8192 && n % 32 === 0)
  && typeof c.frames === 'number' && Number.isInteger(c.frames) && c.frames >= 5 && (c.frames - 5) % 17 === 0;
