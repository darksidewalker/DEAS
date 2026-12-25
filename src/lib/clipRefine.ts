import type { H3LatentUpscale, H3RegenerateUpscale, VideoIntentV1 } from './videoIntent';
import type { H3Clip } from './jobs';

/**
 * Refine a saved clip (native `jobs_clip_refine.rs`, issue #96): a finished H3 Continuity checkpoint runs through Hi-Res Regenerate or the
 * learned latent upscale without being sampled again. The checkpoint is only read, so each pass starts from the same draft.
 */
export interface H3ClipRefineIntentV1 {
  recipeId: 'h3-clip-refine';
  version: 1;
  family: 'minimax-h3';
  model: string; textEncoder: string; vae: string; audioVae: string;
  session: string; clipId: string;
  /** The chosen clip's own size and cumulative length: the backend refuses a checkpoint that is not exactly this. */
  width: number; height: number; frames: number;
  prompt: string;
  /** Reference pictures of a REF2VA clip (backend inputs, in its `<Picture N>` order): they are not saved with the clip. */
  references?: string[];
  seed: number; steps: number; sampler: string; scheduler: string; shiftVideo: number; shiftAudio: number;
  latentUpscale: H3LatentUpscale | H3RegenerateUpscale;
  loras?: VideoIntentV1['loras'];
  options?: VideoIntentV1['options'];
  outputPrefix: string;
  output?: VideoIntentV1['output'];
}
/** Core's reference node takes this many pictures (`jobs_clip_refine::MAX_REFERENCES`). */
export const maxClipReferences = 9;
/** DEAS's reader for a saved clip (`deas_h3_stream_video.py`) and the streaming saver every pass uses. */
export const clipRefineNodes = ['DEAS_H3ClipLoad', 'DEAS_H3StreamVideoSave'] as const;
export type RefinableClip = H3Clip & { frames: number; width: number; height: number };
/** A listed clip that can be refined: its size is on H3's 32-pixel grid and its length on 17k + 5 (`jobs_clip_refine::valid`). */
export const isRefinable = (c: H3Clip): c is RefinableClip =>
  [c.width, c.height].every(n => typeof n === 'number' && Number.isInteger(n) && n >= 32 && n <= 8192 && n % 32 === 0)
  && typeof c.frames === 'number' && Number.isInteger(c.frames) && c.frames >= 5 && (c.frames - 5) % 17 === 0;
