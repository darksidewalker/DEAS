import { defaultOptions, type OptionsPref } from './OptionsPanel';
import type { TvePref } from './TvePostControls';
import { defaultWildcard, type WildcardRules } from '../../lib/wildcard';

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** Options fields that differ from their defaults (absent fields from older saves count as default). */
export function changedOptions(pref: OptionsPref): string[] {
  return (Object.keys(defaultOptions) as (keyof OptionsPref)[]).filter(k => pref[k] !== undefined && !same(pref[k], defaultOptions[k]));
}

/** Wildcards: the switch plus authored rules; seed, rerolls and picked values change on their own and are not "settings". */
export function activeWildcards(enabled: boolean, rules: WildcardRules): string[] {
  const authored = (['style', 'token_budget', 'auto_reroll', 'variables_json'] as const).filter(k => !same(rules[k], defaultWildcard[k]));
  return enabled ? ['enabled', ...authored] : [];
}

/** The TVE stages each have their own card (`tve-*`), tagged TVE in the dock. */
export type TveCategoryId = 'tve-rtx' | 'tve-loop' | 'tve-relay' | 'tve-frame';
export type PostCategoryId = 'audio' | 'latent' | 'regenerate' | 'face-analysis' | 'sam' | 'refine' | 'model' | 'derope' | TveCategoryId;
export const tveCategories: readonly TveCategoryId[] = ['tve-rtx', 'tve-loop', 'tve-relay', 'tve-frame'];
export const isTveCategory = (id: PostCategoryId): id is TveCategoryId => (tveCategories as readonly string[]).includes(id);

export const postCategoryOrder: readonly PostCategoryId[] = [
  'audio',
  'latent',
  'regenerate',
  'face-analysis',
  'sam',
  'refine',
  'model',
  'derope',
  ...tveCategories,
];

export interface PostBadgeInput {
  video: boolean;
  audio: boolean;
  latent: boolean;
  streamDecode?: boolean;
  tve: TvePref;
  refine: boolean;
  imageUpscaleModel?: string;
  sam: boolean;
  audioMode: string;
  music?: boolean;
  h3Video?: boolean;
  h3Image?: boolean;
  moss?: boolean;
  latentSpikeGuard?: boolean;
  regenerate?: boolean;
  /** Spatial tiling is an opt-in since 0.3.63 (default off), so turning it on counts. */
  regenerateTiling?: boolean;
  samVideoCuts?: boolean;
  faceRefine?: boolean;
  faceRefinePrimaryOnly?: boolean;
  refineTiled?: boolean;
  derope?: boolean;
  deropeKeepBackground?: boolean;
  deropeDistilled?: boolean;
}

/** Active post-processing functions per category for the current pipeline. */
export function postCategoryFunctions(p: PostBadgeInput): Record<PostCategoryId, string[]> {
  const h3Video = p.video && (p.h3Video ?? true);
  const imageEligible = !p.video && !p.music;
  const refineEligible = imageEligible && !p.h3Image && !p.moss;
  return {
    audio: p.audio && p.audioMode !== 'off' ? ['audio'] : [],
    latent: [...(p.video && p.latent ? ['latent', ...(p.latentSpikeGuard ? ['latent.spikeGuard'] : [])] : []), ...(h3Video && p.streamDecode ? ['streamDecode'] : [])],
    regenerate: h3Video && p.regenerate ? ['regenerate', ...(p.regenerateTiling ? ['regenerate.tiling'] : [])] : [],
    'face-analysis': (h3Video || imageEligible && p.h3Image) && p.faceRefine ? ['faceRefine', ...(h3Video && p.samVideoCuts ? ['faceAnalysis.cuts'] : []), ...(p.faceRefinePrimaryOnly ? ['faceRefine.primaryOnly'] : [])] : [],
    sam: imageEligible && p.sam ? ['sam'] : [],
    refine: refineEligible && p.refine ? ['refine', ...(p.refineTiled ? ['refine.tiled'] : [])] : [],
    model: (p.video ? p.tve.upscaleModel : refineEligible && p.refine && p.imageUpscaleModel) ? ['upscale'] : [],
    derope: h3Video && p.derope ? [
      'derope',
      ...(p.deropeKeepBackground ? ['derope.keepBackground'] : []),
      ...(p.deropeDistilled ? ['derope.distilled'] : []),
    ] : [],
    'tve-rtx': p.video ? (['denoise', 'deblur', 'rtxUpscale'] as const).filter(k => p.tve[k]) : [],
    'tve-loop': p.video && p.tve.loop ? ['loop'] : [],
    'tve-relay': p.video && p.tve.relayVsr ? ['relayVsr'] : [],
    'tve-frame': p.video && p.tve.frameGen ? ['frameGen'] : [],
  };
}

