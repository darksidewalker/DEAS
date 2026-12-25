import { defaultOptions, type OptionsPref } from './OptionsPanel';
import type { TvePref } from './TvePostControls';
import { defaultWildcard, type WildcardRules } from '../../lib/wildcard';

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** Options fields that differ from their defaults (absent fields from older saves count as default). */
export function changedOptions(pref: OptionsPref): string[] {
  return (Object.keys(defaultOptions) as (keyof OptionsPref)[]).filter(k => pref[k] !== undefined && (k !== 'multiPass' || pref[k].enabled) && !same(pref[k], defaultOptions[k]));
}

/** The Options card (or field) a changed preference belongs to, as its label key. */
export const optionLabelKey = (key: string) => `studio.run.opt.${({ tile: 'vae.tile', threshold: 'cache.threshold', chunkHeadroom: 'chunking' } as Record<string, string>)[key] ?? key}`;
export const wildcardLabelKeys: Record<string, string> = { enabled: 'wildcards.enabled', style: 'wildcards.style', token_budget: 'wildcards.budget', auto_reroll: 'wildcards.auto', variables_json: 'wildcards.custom' };

/** Wildcards: the switch plus authored rules; seed, rerolls and picked values change on their own and are not "settings". */
export function activeWildcards(enabled: boolean, rules: WildcardRules): string[] {
  const authored = (['style', 'token_budget', 'auto_reroll', 'variables_json'] as const).filter(k => !same(rules[k], defaultWildcard[k]));
  return enabled ? ['enabled', ...authored] : [];
}

/** The TVE stages each have their own card (`tve-*`), tagged TVE in the dock. */
export type TveCategoryId = 'tve-rtx' | 'tve-loop' | 'tve-relay' | 'tve-frame';
export type PostCategoryId = 'audio' | 'latent' | 'stream' | 'regenerate' | 'face-analysis' | 'sam' | 'refine' | 'model' | 'derope' | 'drafts' | TveCategoryId;
export const tveCategories: readonly TveCategoryId[] = ['tve-rtx', 'tve-loop', 'tve-relay', 'tve-frame'];
export const isTveCategory = (id: PostCategoryId): id is TveCategoryId => (tveCategories as readonly string[]).includes(id);

export const postCategoryOrder: readonly PostCategoryId[] = [
  'audio',
  'latent',
  'stream',
  'regenerate',
  'face-analysis',
  'sam',
  'refine',
  'model',
  'derope',
  'drafts',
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
  /** Keep a draft of each clip for a later finish. */
  keepDraft?: boolean;
  /** The pack's RTX refiner node fact for an IMAGE run (the `choices` truth): `false` = definitively
   * absent, so the pressed image Run sends no `rtxPost` (the still law drops the stage) and the image
   * count excludes it (W5). Absent/true = present or unknown (counted, "absent choices = unknown,
   * allowed"). Video is untouched by this fact: the video count stands, and an active remembered stage
   * still composes into `videoPost` - but the missing node name lands in the run row's `unavailable`
   * dependency list (Workbench's video-post dependency push), so the pressed Run is BLOCKED there with
   * the node named in the button title; no row is ever sent to be refused downstream (pinned in
   * Workbench.part1.test.tsx, "node-less pack"). */
  rtxNode?: boolean;
}

/** Active post-processing functions per category for the current pipeline. */
export function postCategoryFunctions(p: PostBadgeInput): Record<PostCategoryId, string[]> {
  const h3Video = p.video && (p.h3Video ?? true);
  const imageEligible = !p.video && !p.music;
  const refineEligible = imageEligible && !p.h3Image && !p.moss;
  return {
    audio: p.audio && p.audioMode !== 'off' ? ['audio'] : [],
    latent: p.video && p.latent ? ['latent', ...(p.latentSpikeGuard ? ['latent.spikeGuard'] : [])] : [],
    // The bounded stream switch rides its own category now (owner decision 2026-12-15, option a); the
    // count is the family-gated streamRequested, so H3, LTX and Wan rows all count it.
    stream: p.streamDecode ? ['streamDecode'] : [],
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
    drafts: p.video && p.keepDraft ? ['drafts'] : [],
    // Image runs carry the same RTX refine stages as video (`rtxPost`, owner ruling 2026-12-13: every image
    // family); every other TVE category stays video-only. The image side derives from the SAME predicate
    // as the other image cards (no duplicated `image` prop). The count describes the FULL image Run path:
    // the viewer's refine/upscale-only (`only`) and AutoRefine passes drop `rtxPost` by design (the
    // `only` arm of buildImageIntent and refineObjects' delete loop), so those runs are EXCLUDED from
    // what this badge claims (D10); a music pipeline carries no RTX stage at all. The node-missing path
    // (W5) is the third drop: a pack without `DaSiWa_RTX_UpscalerRefiner` sends no `rtxPost` on the
    // pressed image Run either, so `rtxNode: false` excludes those stages while the video count stands.
    'tve-rtx': (p.video || (imageEligible && p.rtxNode !== false)) ? (['denoise', 'deblur', 'rtxUpscale'] as const).filter(k => p.tve[k]) : [],
    'tve-loop': p.video && p.tve.loop ? ['loop'] : [],
    'tve-relay': p.video && p.tve.relayVsr ? ['relayVsr'] : [],
    'tve-frame': p.video && p.tve.frameGen ? ['frameGen'] : [],
  };
}

