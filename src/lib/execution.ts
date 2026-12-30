import { activeDials, isDialRows, type DialRow } from './dials.ts';
import { applyLyingSigma, isLyingSigma, lyingSigmaScheduleIssue, type LyingSigmaSettings } from './lyingSigma.ts';
import { applyMultiPass, isMultiPassBlock, type MultiPassBlock } from './multiPass.ts';
import families from '../families/builtin.json' with { type: 'json' };
import {checkModel} from './modelCheck.ts';
import type {LocalModel} from './models';
import {isComponentOverrides,type ComponentSlot} from './modelComponents.ts';
import { namingStages, safeOutputPrefix } from './outputNaming.ts';
import { isWildcardRules, wildcardNode, type WildcardRules } from './wildcard.ts';
import type { H3LatentUpscale, H3RegenerateUpscale, VideoPost } from './videoIntent.ts';
import type { H3FaceRefineBlock } from './sam3.ts';
/** DEAS-owned diagnostic intent, not a Director/video recipe or widget schema. */
/** Names the mask doors hand out: the `native_mask_upload` uuid form (`deas-masks/<uuid>.png`,
 * and the Studio's per-run masks / editor composites which carry the ` [temp]` suffix) AND the
 * content-addressed sha256 form (`deas-masks/<64 lowercase hex>.png`, PR12 decision 1) — the same
 * forms the native `mask_name` accepts on the `inputMask` and `regions[].mask` seats (PR13 stage 1
 * M2); object_info never lists that subfolder. */
export const isUploadedMask = (name: string) =>
  /^deas-masks\/(?:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|[0-9a-f]{64})\.png( \[temp\])?$/u.test(name);

// Same grammar as native `model_name`; backend IDs can use either path separator.
const safeModel = (id: unknown): id is string => typeof id === 'string' && new TextEncoder().encode(id).length <= 255 && id.split('/').every(segment =>
  segment.length > 0 && segment !== '.' && segment !== '..' && segment.trim() === segment && !/[\p{Cc}\\:%]/u.test(segment));
export const animaLoraNode = 'DEAS_AnimaLoraLoader';
export const safeComfyModel = (id: unknown): id is string => typeof id === 'string' && safeModel(id.replace(/\\/g, '/'));

export interface DiagnosticImageIntentV1 {
  readonly nameStages?: readonly import('./outputNaming').NamingStage[];
  readonly recipeId: 'checkpoint-text-to-image-diagnostic';
  readonly version: 1;
  readonly positivePrompt: string;
  readonly negativePrompt: string;
  readonly checkpoint: string;
  readonly seed: number;
  readonly width: number;
  readonly height: number;
  readonly steps: number;
  readonly cfg: number;
  /** Any sampler/scheduler the backend lists in object_info. */
  readonly sampler: string;
  readonly scheduler: string;
  readonly lyingSigma?: LyingSigmaSettings;
  readonly animaLoraRemap?: boolean;
  readonly outputPrefix: string;
  /** Optional LoRA chain applied after the checkpoint; strength feeds both model and CLIP. */
  readonly loras?: readonly { readonly name: string; readonly strength: number }[];
  /** Dial Rack rows (docs/DIALS.md) for the image families that declare `dials` (MOSS-Image, Krea 2): constant strengths only, a still has no clip clock for a time curve. */
  readonly dials?: readonly DialRow[];
  /** Image-to-image: a file name from the backend's input folder plus denoise strength (given together). */
  readonly inputImage?: string;
  readonly denoise?: number;
  /** Inpaint mask uploaded by `native_mask_upload` (`deas-masks/<uuid>.png [temp]`, white = repaint), at the unresized source's size. */
  readonly inputMask?: string;
  /** Gaussian mask radius in source pixels; 0 disables it (same kernel/sigma as SwarmUI). */
  readonly maskBlur?: number;
  /** Source-pixel context crop, processed at exact model-aligned target dimensions, then composited back. */
  readonly inpaintCrop?: {readonly x:number;readonly y:number;readonly width:number;readonly height:number;readonly targetWidth:number;readonly targetHeight:number};
  /** Up to 4 extra images (input or `[output]` files) pasted onto the source in source pixels before encoding. */
  readonly inputLayers?: readonly { readonly image: string; readonly x: number; readonly y: number; readonly width: number; readonly height: number }[];
  readonly inputResize?: { readonly width: number; readonly height: number; readonly crop: 'disabled' | 'center'; readonly pad?: { readonly left: number; readonly right: number; readonly top: number; readonly bottom: number } };
  /** Load `checkpoint` as a diffusion model (UNETLoader) with its own text encoder (CLIPLoader type) and VAE. */
  readonly diffusion?: { readonly textEncoder: string; readonly textEncoder2?: string; readonly clipType: string; readonly vae: string; /** Family id when several families share a CLIP type (Chroma / Chroma Radiance). */ readonly family?: string };
  /** Family id for checkpoint-loader families whose recipe points (latent, patch) differ from the plain graph. */
  readonly family?: string;
  readonly componentOverrides?:Record<ComponentSlot,boolean>;
  /** MiniMax H3 image edit (native compiler only): sigma shifts; the native graph samples the source as the first frame of a 5-frame pass. */
  readonly h3Edit?: { readonly shiftVideo: number; readonly shiftAudio: number; /** The NAMED opt-in for the Director still arm (`jobs::h3_ref2img_engaged`): `true` runs the picture through MiniMaxH3Director with a free canvas and denoise 1; absent or `false` is the stock picture-edit arm. `audioVae` and `refmods` travel with it. */ readonly ref2img?: boolean; /** Director stills only: the audio VAE the Director guide's audio socket loads, and its rows (RefMod slots 1–8 in row order). Both travel with `ref2img`. */ readonly audioVae?: string; readonly refmods?: readonly { readonly slot: number; readonly name: string; readonly strength: number; readonly description?: string }[] };
  /** H3 still-image refinement, compiled and validated natively with h3Edit. */
  readonly faceRefine?: H3FaceRefineBlock;
  /** The RTX refine/upscale stage on image rows — any image family, any image mode (owner ruling 2026-12-13): the stage the video page remembers in its TVE controls. The compiler refuses rows carrying a leg whose output canvas it cannot measure (`refine` / `inputResize` / `inpaintCrop` / a reshaping `latentUpscale`), and the viewer's refine/upscale-only and AutoRefine passes never attach it. */
  readonly rtxPost?: VideoPost['rtx'];
  /** H3 edits only (native compiler): DaSiWaH3TiledUpscale after the sampler, or Hi-Res Regenerate in its place — the same node, recipe and words H3 video sends; never with a mask. */
  readonly latentUpscale?: H3LatentUpscale | H3RegenerateUpscale;
  /** SDXL ReVision (checkpoint-loader families only): a reference picture from the backend input folder, encoded by a CLIP-vision model and blended into the positive conditioning at `strength`. */
  readonly imageReference?: { readonly visionModel: string; readonly images: readonly { readonly image: string; readonly strength: number }[] };
  /** PR13 stage 1 — regional prompting: up to 8 per-region prompts inside masks/areas of the SAME image. The global positivePrompt owns the BACKGROUND only — the base entry covers the whole image and each region is an ADDITIONAL conditioning entry (at strength s it blends with the base per pixel as (base·1 + region·s)/(1+s), 50/50 at s=1); negativePrompt stays image-wide. Image modes only (the door's upscale row refuses the key - at denoise 0 a region conditioning can never be visible; the H3 arms refuse the pair). PR13 stage 3 (owner direction 2026-12-15): inpaint ADMITS regions - the inpaint leg preserves the unmasked source while the regions push into the edited sections in ONE render. */
  readonly regions?: readonly RegionSpec[];
  /** Family-native conditioning; ordered references, no CLIP-vision model or strength. */
  readonly nativeImageReference?: { readonly method: 'qwen-image-2.1' | 'krea-2' | 'moss-image' | 'minimax-h3'; readonly images: readonly string[]; /** MD-12: the core node's reference-resize knob (integer 0..4096), qwen-image-2.1 rows only. */ readonly resolution?: number };
  /** MOSS-Image Skip Layer Guidance: comma-separated layer numbers (e.g. "22, 24, 26") patched onto the uncond branch via core SkipLayerGuidanceDiTSimple; absent means the unchanged graph. */
  readonly skipLayers?: string;
  /** Workbench Options: model patches (one attention backend, step cache, torch.compile) and tiled VAE. */
  readonly options?: RunOptions;
  /** Model-fixed schedule (steps + 1 values, descending to 0): ManualSigmas → SamplerCustomAdvanced replaces KSampler; `scheduler` is then unused. */
  readonly sigmas?: readonly number[];
  /** Optional original DaSiWa preset/wildcard plugin, prepended by the manual prompts. */
  readonly wildcard?: WildcardRules;
  /** Image-to-image: upscale model run on the source before `inputResize`, which then sets the exact size. */
  readonly upscaleModel?: string;
  /** Post pass after the first decode (SwarmUI refiner/upscale): optional upscale model, exact resize, second sampling at `denoise` with the same model, prompts and seed; `sigmas` is required exactly when the first pass has them. */
  readonly refine?: { readonly width: number; readonly height: number; readonly denoise: number; readonly upscaleModel?: string; readonly sigmas?: readonly number[];
    /** Sample the refine pass in overlapping latent tiles (DaSiWa Tiled Diffusion): tile = the model's native size, overlap blended per step. */
    readonly tiled?: { readonly tileWidth: number; readonly tileHeight: number; readonly overlap: number } };
  /** Follow-up passes over the finished first generation, before `refine`; the first generation is kept as Original. */
  readonly multiPass?: MultiPassBlock;
  /** Options → Output: DaSiWa saver file format and 0–100 compression (PNG level / WebP quality); core SaveImage ignores them. */
  /** Options → Preview only: results stay in ComfyUI's temp folder instead of the output folder. */
  readonly previewOnly?: true;
  readonly imageFormat?: 'png' | 'webp';
  readonly imageCompression?: number;
  /** The saved size when it is not on the model's grid: `width`/`height` is the rendered canvas, the savers write its middle. */
  readonly exactSize?: { readonly width: number; readonly height: number };
}
/** Native conditioning node shared by recipe emission and Studio prerequisite checks. */
export const nativeImageReferenceEncoders = Object.freeze({
  'qwen-image-2.1': 'TextEncodeQwenImage21',
  'krea-2': 'DEAS_ImagePromptEncode',
  'moss-image': 'DEAS_ImagePromptEncode',
  'minimax-h3': 'MiniMaxH3ReferenceToVideo',
} as const);
/** H3 has 9 core reference slots; the edited picture is always `<Picture 1>`. */
/** Protocol sanity bound on a LoRA list (mirrors `jobs::MAX_RUN_LORAS`), not a product limit. */
export const maxRunLoras = 1024;
/** PR13 stage 1: the closed cap on one row's `regions` entries (mirrors `jobs::MAX_REGIONS`). */
export const maxRegions = 8;
/** One PR13 regional-prompting entry: EXACTLY one locator (mask placement OR area rectangle). */
export interface RegionSpec {
  /** A `deas-masks/` placement (the queue door's `mask:<lane>/<slot>` form resolves before the intent). */
  readonly mask?: string;
  /** A rectangle as fractions 0..1; all four required, width/height > 0, x+width and y+height within 1. */
  readonly area?: { readonly x: number; readonly y: number; readonly width: number; readonly height: number };
  /** The region's prompt; non-empty, at most 16384 UTF-16 units, no NUL. */
  readonly prompt: string;
  /** 0..10 (default 1): the stock nodes' `strength`. At 1 a region is a 50/50 blend with the base, NOT a replacement. `style:"invoke"` caps it at 2.0 — the measured fp16-overflow law (above it the scaled conditioning overflows the model's activations mid-denoise and the row renders BLACK); use "stock" for stronger regional blending. */
  readonly weight?: number;
  /** Integer >= 0, tie-break only: entries apply in ascending order, stable on ties in row order. DEAS-defined semantics — no Invoke precedent. */
  readonly order?: number;
  /** PR13 stage 2: "stock" (default) compiles the stage-1 ConditioningSet* chain; "invoke" compiles the DaSiWa pack's per-family invoke node (anima → DaSiWaRegionalAnimaPrompting, krea-2 → DaSiWaRegionalKrea2Prompting, sdxl → DaSiWaRegionalSdxlPrompting — the ported InvokeAI cross-attention mask). Closed vocabulary; the row is ONE mechanism — an explicit "stock" beside an "invoke" refuses, "invoke" is mask-shaped (area locators refuse), and it is admitted on the anima, krea-2 and sdxl families only. */
  readonly style?: 'stock' | 'invoke';
}
export const nativeImageReferenceLimit = (method: string | undefined): number => method === 'minimax-h3' ? 8 : method === 'qwen-image-2.1' ? 16 : 4;

export interface RunOptions {
  /** `ModelAttentionBackend` choice; exclusive with `sage`. */
  readonly attention?: string;
  /** `PathchSageAttentionKJ` mode (KJNodes). */
  readonly sage?: string;
  readonly cache?: { readonly node: 'EasyCache' | 'LazyCache'; readonly threshold: number };
  /** `TorchCompileModel` backend. */
  readonly compile?: string;
  /** Tile edge for VAEDecodeTiled/VAEEncodeTiled, 256–4096 in steps of 64. */
  readonly vaeTile?: number;
  /** Videos of a family with measured settings: sparse attention, and small first steps (`overdrive.ts`). */
  readonly speed?: 'fast' | 'overdrive';
}

/** Supply fresh, verified backend identities. This pure compiler performs no discovery. */
export const isGguf = (name: string) => /\.gguf$/i.test(name);
export const clipLoaderName = (name: string, dual = false) => `${dual ? 'DualCLIPLoader' : 'CLIPLoader'}${isGguf(name) ? 'GGUF' : ''}`;
export interface RecipeAllowlist {
  readonly faceRefineStill?: boolean;
  readonly deropeKeepBackground?: boolean;
  readonly h3LatentSharpness?: boolean;
  /** Node pack >= 0.5.62: Enhanced Upscale `temporal_join` / `tile_references` / `tile_memory_estimate`. */
  readonly h3LowVramTiling?: boolean;
  readonly h3RegenerateOriginal?: boolean;
  readonly h3RegenerateTuning?: boolean;
  readonly h3RegenerateTemporal?: boolean;
  /** Node pack 0.5.68: Hi-Res Regenerate `refine_start` (start-noise refine strength). */
  readonly h3RegenerateStart?: boolean;
  /** Node pack 0.5.71: RTX Upscaler & Refiner `disk_output` (off/auto/always). */
  readonly rtxDiskOutput?: boolean;
  readonly videoPreviews?: Record<string, import('./videoPreview').VideoPreviewConfig>;
  readonly nodes: readonly string[];
  readonly checkpoints: readonly string[];
  readonly loras?: readonly string[];
  readonly images?: readonly string[];
  readonly samplers: readonly string[];
  readonly schedulers: readonly string[];
  readonly diffusionModels?: readonly string[];
  readonly ggufDiffusionModels?: readonly string[];
  readonly ggufTextEncoders?: readonly string[];
  readonly ggufClipTypes?: readonly string[];
  readonly ggufDualTextEncoders?: readonly string[];
  readonly ggufDualClipTypes?: readonly string[];
  readonly textEncoders?: readonly string[];
  /** `DualCLIPLoader` combos for two-encoder families (Flux.1, SD3); absent on older backends. */
  readonly dualTextEncoders?: readonly string[];
  readonly dualClipTypes?: readonly string[];
  readonly clipTypes?: readonly string[];
  readonly visionModels?: readonly string[];
  readonly vaes?: readonly string[];
  readonly attention?: readonly string[];
  readonly sage?: readonly string[];
  readonly compile?: readonly string[];
  /** Owned GPU environment only: whether Triton (needed by Torch Compile's `inductor` backend) is installed. Absent = not judged (external or CPU backend). */
  readonly triton?: boolean;
  /** Owned environment only: its installed plan has the NVIDIA GPU RTX Video needs. The node pack lists its RTX nodes on every card. Absent = not judged. */
  readonly rtxHardware?: boolean;
  /** Owned environment only: its saved startup selects an attention kernel Torch Dynamo cannot trace, which makes `inductor` unusable whatever Triton is. Absent = not judged. */
  readonly attentionCompileUnsafe?: boolean;
  readonly upscaleModels?: readonly string[];
  readonly latentUpscaleModels?: readonly string[];
  /** Core `FrameInterpolationModelLoader` files (RIFE) and the installed RTX node's upscale modes, for TVE post-processing. */
  readonly frameInterpolationModels?: readonly string[];
  /** The installed DEAS stream saver takes the RelayVSR inputs (streamed TVE RelayVSR). */
  readonly relayVsrStream?: boolean;
  /** Owned backend only: RelayVSR models (`diffusionModels`) and Flash decoders (`vaes`) identified by safetensors header, with their x2/x4 scale. Absent = not inspectable. */
  readonly relayVsr?: { readonly models: readonly { readonly name: string; readonly scale: number }[]; readonly vaes: readonly { readonly name: string; readonly scale: number }[] };
  readonly rtxUpscaleModes?: readonly string[];
  readonly h3LatentUpscaleModels?: readonly string[];
  /** `AudioEncoderLoader` choices (SheetSage2 for YuE2 covers); absent on older backends. */
  readonly audioEncoders?: readonly string[];
}
export type ApiLink = readonly [nodeId: string, outputIndex: number];
export interface ApiNode {
  readonly class_type: string;
  readonly inputs: Readonly<Record<string, string | number | boolean | ApiLink>>;
}
export interface CompiledRecipe {
  readonly recipeId: DiagnosticImageIntentV1['recipeId'];
  readonly version: 1;
  readonly graph: Readonly<Record<string, ApiNode>>;
  readonly requiredNodes: readonly string[];
  readonly requiredModels: readonly { readonly kind: 'checkpoint' | 'diffusionModel' | 'textEncoder' | 'vae'; readonly identifier: string }[];
  readonly generationReady: false;
}

export type RecipeErrorCode = 'INVALID_ALLOWLIST' | 'MISSING_CAPABILITY' | 'MISSING_MODEL' | 'INVALID_INTENT' | 'UNKNOWN_RECIPE' | 'UNSUPPORTED_VERSION' | 'INVALID_INPUT';
export class RecipeCompileError extends Error {
  readonly code: RecipeErrorCode;
  readonly field: string;
  readonly remedy: string;
  constructor(code: RecipeErrorCode, field: string, message: string, remedy: string) {
    super(`${field}: ${message}`);
    this.name = 'RecipeCompileError';
    this.code = code;
    this.field = field;
    this.remedy = remedy;
  }
}
function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/** Bounds are diagnostic resource guards, not a claim of available GPU memory. */
/** The canvas grid the family plugin names; the 8-px latent cell without one. */
function canvasGrid(input: Record<string, unknown>): number {
  const id = typeof input.family === 'string'
    ? input.family
    : isRecord(input.diffusion) && typeof input.diffusion.family === 'string'
      ? input.diffusion.family
      : undefined;
  return (families as { id?: string; multiple?: number }[]).find(f => f.id === id)?.multiple ?? 8;
}

/** Mirror of `jobs::conditioning_canvas`: the row's own size, or beside an `inpaintCrop` the source size rounded up to the grid. */
function conditioningCanvas(input: Record<string, unknown>): { width: number; height: number } {
  const width = input.width as number, height = input.height as number;
  if (input.inpaintCrop === undefined) return { width, height };
  const d = input.diffusion, r = input.nativeImageReference;
  const grid = Math.max(canvasGrid(input),
    isRecord(d) && d.clipType === 'moss_image' ? families.find(f => f.id === 'moss-image')!.multiple! : 8,
    isRecord(r) && r.method === 'qwen-image-2.1' ? 32 : 8);
  return { width: Math.ceil(width / grid) * grid, height: Math.ceil(height / grid) * grid };
}

function validateIntent(input: unknown): DiagnosticImageIntentV1 {
  if (!isRecord(input)) throw new RecipeCompileError('INVALID_INTENT', 'intent', 'Expected a domain intent object.', 'Provide the explicit versioned diagnostic text-to-image intent.');
  if (input.recipeId !== 'checkpoint-text-to-image-diagnostic') throw new RecipeCompileError('UNKNOWN_RECIPE', 'recipeId', 'Unknown recipe identity.', 'Use checkpoint-text-to-image-diagnostic; Director/video recipes are not implemented.');
  if (input.version !== 1) throw new RecipeCompileError('UNSUPPORTED_VERSION', 'version', 'Only numeric version 1 is supported.', 'Provide version: 1 without coercion or migrate the original intent explicitly.');
  const fields = ['recipeId', 'version', 'positivePrompt', 'negativePrompt', 'checkpoint', 'seed', 'width', 'height', 'steps', 'cfg', 'sampler', 'scheduler', 'outputPrefix'];
  const invalid = (field: string, message: string, remedy: string): never => {
    throw new RecipeCompileError('INVALID_INPUT', field, message, remedy);
  };
  // PLAN D-15 (mirror of `jobs::canvas_fields` and `jobs::family_grid_refusal`): the family
  // plugin's `multiple` is the grid that family's pictures sit on, and it must divide every
  // canvas edge — the canvas itself, a refine pass, an input resize, an inpaint crop target.
  // Only an EXPLICIT family id resolves it (families share CLIP types whose grids differ),
  // and an unnamed, unknown or grid-less family keeps the 8-cell latent floor: the native
  // law invents no constraint, so neither does this one.
  const familyGrid = canvasGrid(input);
  for (const key of Object.keys(input)) {
    if (!fields.includes(key) && !['nameStages', 'lyingSigma', 'animaLoraRemap', 'loras', 'inputImage', 'denoise', 'diffusion', 'family', 'inputResize', 'inputMask', 'maskBlur', 'inpaintCrop', 'inputLayers', 'options', 'sigmas', 'wildcard', 'upscaleModel', 'refine', 'multiPass', 'imageFormat', 'imageCompression', 'previewOnly', 'imageReference', 'nativeImageReference', 'skipLayers', 'regions', 'dials', 'exactSize'].includes(key)) invalid(key, 'Unknown domain intent field.', 'Remove unsupported fields; do not pass widget or canvas state.');
  }
  if (Object.hasOwn(input,'animaLoraRemap')&&typeof input.animaLoraRemap!=='boolean') invalid('animaLoraRemap','Expected a boolean.','Turn Anima LoRA compatibility on or off.');
  if (Object.hasOwn(input,'lyingSigma')&&!isLyingSigma(input.lyingSigma)) invalid('lyingSigma','Invalid Lying Sigma settings.','Use factor -0.999..1 and 0 <= startPercent < endPercent <= 1.');
  for (const field of fields) {
    if (!Object.hasOwn(input, field)) invalid(field, 'Missing required intent field.', 'Supply this explicit DEAS-owned intent field; no defaults are inferred.');
  }
  for (const field of ['positivePrompt', 'negativePrompt']) {
    const text = input[field];
    if (typeof text !== 'string' || text.length > 16384 || text.includes('\u0000')) invalid(field, 'Expected a prompt string of at most 16384 characters without NUL.', 'Supply a bounded prompt string; an empty prompt is permitted.');
  }
  if (!safeComfyModel(input.checkpoint)) invalid('checkpoint', 'Unsafe model identifier.', 'Use the exact verified relative identifier, never a host path or URL.');
  if (Object.hasOwn(input, 'inputImage') !== Object.hasOwn(input, 'denoise')) invalid('inputImage', 'inputImage and denoise must be given together.', 'Supply both for image-to-image or neither for text-to-image.');
  if (Object.hasOwn(input, 'inputImage') && !safeModel(input.inputImage)) invalid('inputImage', 'Unsafe input image identifier.', 'Use a file name from the backend input folder.');
  if (Object.hasOwn(input, 'denoise') && !(typeof input.denoise === 'number' && Number.isFinite(input.denoise) && input.denoise >= 0 && input.denoise <= 1)) invalid('denoise', 'Denoise must be a finite number in [0, 1].', 'Supply a denoise strength between 0 and 1.');
  if (Object.hasOwn(input, 'inputMask') && (!Object.hasOwn(input, 'inputImage') || Object.hasOwn(input, 'inputResize')
    || !isUploadedMask(String(input.inputMask)))) invalid('inputMask', 'Invalid inpaint mask.', 'Upload the mask natively and use it with an unresized inputImage.');
  if (Object.hasOwn(input, 'maskBlur') && (!input.inputMask || !Number.isSafeInteger(input.maskBlur) || (input.maskBlur as number) < 0 || (input.maskBlur as number) > 31 || (input.maskBlur as number) >= Math.min(input.width as number,input.height as number))) invalid('maskBlur','Invalid mask blur.','Use an integer radius 0..31 smaller than the source edges, with inputMask.');
  if (Object.hasOwn(input,'inpaintCrop')) {
    const c=input.inpaintCrop;
    if (!input.inputMask || !isRecord(c) || Object.keys(c).length!==6 || !['x','y','width','height','targetWidth','targetHeight'].every(k=>Number.isSafeInteger(c[k]) && (c[k] as number)>=(['x','y'].includes(k)?0:1) && (c[k] as number)<=8192)
      || (c.x as number)+(c.width as number)>(input.width as number) || (c.y as number)+(c.height as number)>(input.height as number)
      || !['targetWidth','targetHeight'].every(k=>(c[k] as number)>=8 && (c[k] as number)%familyGrid===0) || (c.targetWidth as number)*(c.targetHeight as number)>16_777_216) invalid('inpaintCrop','Invalid inpaint crop.','Use a bounded source rectangle and a target on the model family\'s canvas grid, with inputMask.');
  }
  // Beside a crop, width and height only name the source picture; the model works on the crop's target.
  const edgeStep=input.inpaintCrop===undefined?8:1;
  const canvas=conditioningCanvas(input);
  const layers = input.inputLayers;
  if (Object.hasOwn(input, 'inputLayers') && (!Object.hasOwn(input, 'inputImage') || !Array.isArray(layers) || layers.length < 1 || layers.length > 4
    || !layers.every(l => isRecord(l) && Object.keys(l).length === 5 && safeModel(l.image) && ['x', 'y', 'width', 'height'].every(k =>
      Number.isSafeInteger(l[k]) && (l[k] as number) <= 8192 && ((l[k] as number) > 0 || ((k === 'x' || k === 'y') && l[k] === 0)))))) invalid('inputLayers', 'Invalid image layers.', 'Supply 1-4 {image, x, y, width, height} in source pixels on an inputImage.');
  if (Object.hasOwn(input,'wildcard')&&!isWildcardRules(input.wildcard)) invalid('wildcard','Invalid wildcard rules.','Use the original node inputs with bounded selections, weights, seed and token budget.');
  const loras = input.loras ?? [];
  if (!Array.isArray(loras) || loras.length > maxRunLoras || !loras.every(l => isRecord(l) && Object.keys(l).length === 2 && safeComfyModel(l.name)
    && typeof l.strength === 'number' && Number.isFinite(l.strength) && Math.abs(l.strength) <= 10)) {
    invalid('loras', 'Invalid LoRA list.', `Supply at most ${maxRunLoras} verified {name, strength in [-10, 10]} entries.`);
  }
  // The generic canvas wall (PLAN D-15): the latent-grid floor 8, the 8192 edge, the 16.7M
  // product, one-latent-cell alignment. The floor used to read 64, which was one family's
  // grid wearing a generic number; the family's own grid is applied below.
  for (const [field, min, max, integer, alignment] of [
    ['seed', 0, Number.MAX_SAFE_INTEGER, true, 1],
    ['width', 8, 8192, true, edgeStep], ['height', 8, 8192, true, edgeStep],
    ['steps', 1, 150, true, 1], ['cfg', 0, 30, false, 1],
  ] as const) {
    const value = input[field];
    if (typeof value !== 'number' || !Number.isFinite(value) || value < min || value > max ||
      (integer && (!Number.isSafeInteger(value) || value % alignment !== 0))) {
      invalid(field, 'Numeric value is out of bounds, unsafe, or unaligned.', `Supply a finite ${integer ? 'safe integer' : 'number'} in [${min}, ${max}]${alignment > 1 ? ` aligned to ${alignment}` : ''}.`);
    }
  }
  if ((input.width as number) * (input.height as number) > 16_777_216) invalid('width', 'Pixel limit exceeded.', 'Use at most 16,777,216 output pixels.');
  for (const field of ['width', 'height'] as const) {
    const value = input[field] as number;
    if (edgeStep > 1 && familyGrid > 8 && Number.isSafeInteger(value) && value % familyGrid !== 0) invalid(field, 'Canvas edge is off the model family grid.', `Supply a multiple of ${familyGrid} for this family: ${value} would be padded inside the model.`);
  }
  if (Object.hasOwn(input, 'inputResize')) {
    const r = input.inputResize;
    const aligned = (v: unknown, min: number) => typeof v === 'number' && Number.isSafeInteger(v) && v >= min && v <= 8192 && v % familyGrid === 0;
    if (!Object.hasOwn(input, 'inputImage') || !isRecord(r) || ![3, 4].includes(Object.keys(r).length)
      || Object.keys(r).some(k => !['width', 'height', 'crop', 'pad'].includes(k)) || !['width', 'height', 'crop'].every(k => Object.hasOwn(r, k))
      || !aligned(r.width, 8) || !aligned(r.height, 8) || !['disabled', 'center'].includes(r.crop as string)) {
      invalid('inputResize', 'Invalid image resize.', 'Supply inputImage + denoise and {width, height, crop} with positive dimensions on the model family\'s canvas grid.');
    }
    const resize = r as Record<string, unknown>;
    const pad = resize.pad;
    if (Object.hasOwn(resize, 'pad') && (!isRecord(pad) || Object.keys(pad).length !== 4 || !['left', 'right', 'top', 'bottom'].every(k => Object.hasOwn(pad, k) && aligned(pad[k], 0)))) {
      invalid('inputResize', 'Invalid padding.', 'Supply exactly four nonnegative pads aligned to 8, at most 8192 each.');
    }
    const pads = pad as Record<string, number> | undefined;
    if ((resize.width as number) + (pads?.left ?? 0) + (pads?.right ?? 0) !== input.width
      || (resize.height as number) + (pads?.top ?? 0) + (pads?.bottom ?? 0) !== input.height) {
      invalid('inputResize', 'Resize plus padding must match output dimensions.', 'Use resize dimensions plus pads equal to intent width and height.');
    }
  }
  const safeChoice = (v: unknown) => typeof v === 'string' && /^[A-Za-z0-9_.-]{1,64}$/u.test(v);
  for (const field of ['sampler', 'scheduler']) {
    if (!safeChoice(input[field])) invalid(field, 'Unsafe recipe enum.', `Choose a ${field} the backend lists.`);
  }
  const d = input.diffusion;
  if (d !== undefined && !(isRecord(d) && [3, 4, 5].includes(Object.keys(d).length) && Object.keys(d).every(k => ['textEncoder', 'textEncoder2', 'clipType', 'vae', 'family'].includes(k))
    && safeComfyModel(d.textEncoder) && safeComfyModel(d.vae) && safeChoice(d.clipType)
    && (d.family === undefined || safeChoice(d.family))
    && (d.textEncoder2 === undefined || (safeComfyModel(d.textEncoder2) && d.textEncoder2 !== d.textEncoder)))) {
    invalid('diffusion', 'Invalid diffusion loader.', 'Supply {textEncoder, clipType, vae}, an optional textEncoder2 for dual encoders and an optional family id.');
  }
  if (input.family !== undefined && !safeChoice(input.family)) invalid('family', 'Unsafe family id.', 'Pass the bundled family id exactly (e.g. lumina2).');
  if (isRecord(d) && d.clipType === 'moss_image') {
    const multiple = families.find(f => f.id === 'moss-image')!.multiple!;
    if (canvas.width % multiple !== 0 || canvas.height % multiple !== 0) invalid('dimensions', `MOSS-Image dimensions must be multiples of ${multiple}.`, 'Use the MOSS-Image canvas grid.');
    if (['inputLayers', 'sigmas'].some(k => Object.hasOwn(input, k))
      || (isRecord(input.options) && Object.keys(input.options).length > 0)
      || (isRecord(input.inputResize) && Object.hasOwn(input.inputResize, 'pad'))) {
      invalid('diffusion', 'MOSS-Image supports plain generation, VAE image-to-image, masked inpaint, LoRAs and the refine/upscale post pass.', 'Disable unverified layers, custom sigmas, padding and model options.');
    }
  }
  // Skip Layer Guidance belongs to MOSS-Image only; empty string means the unchanged graph.
  // Mirror of jobs_video::validate_still_dials for the image families (the H3 Director still is native only).
  if (Object.hasOwn(input, 'dials')) {
    const id = typeof input.family === 'string' ? input.family : isRecord(input.diffusion) ? input.diffusion.family : undefined;
    if (!(families as { id?: string; dials?: string }[]).some(f => f.id === id && f.dials)) invalid('dials', 'The Dial Rack steers MOSS-Image and Krea 2 images only.', 'Remove the dial rows or select one of these families.');
    if (!isDialRows(input.dials) || input.dials.some(row => row.time)) invalid('dials', 'Invalid dial rows.', 'Use at most 8 rows {dial, strength, on?}; a time curve needs a video.');
  }
  if (input.skipLayers !== undefined) {
    const layerCount = families.find(f => f.clipType === 'moss_image')?.skipLayerCount ?? 0;
    if (typeof input.skipLayers !== 'string' || (input.skipLayers !== '' && (!/^\s*[0-9]{1,3}(?:\s*,\s*[0-9]{1,3})*\s*$/u.test(input.skipLayers) || !input.skipLayers.split(',').every(p => Number(p.trim()) < layerCount)))) invalid('skipLayers', 'Invalid skip layers.', `Use comma-separated layer indices below ${layerCount}, or an empty string to disable Skip Layer Guidance.`);
    if (!(isRecord(d) && d.clipType === 'moss_image')) invalid('skipLayers', 'Skip Layer Guidance is only supported on MOSS-Image.', 'Clear skip layers for this family.');
  }
  // Same grammar as native `safe_option`: option enums may carry spaces and `+` (`pytorch attention`, `…fp8_cuda++`).
  const safeOption = (v: unknown) => typeof v === 'string' && /^[A-Za-z0-9 _.+-]{1,64}$/u.test(v) && v.trim() === v;
  const o = input.options;
  if (o !== undefined) {
    const c = isRecord(o) ? o.cache : undefined;
    if (!isRecord(o) || Object.keys(o).some(k => !['attention', 'sage', 'cache', 'compile', 'vaeTile'].includes(k))
      || ['attention', 'sage', 'compile'].some(k => Object.hasOwn(o, k) && !safeOption(o[k]))
      || (Object.hasOwn(o, 'attention') && Object.hasOwn(o, 'sage'))
      || (c !== undefined && !(isRecord(c) && Object.keys(c).length === 2 && ['EasyCache', 'LazyCache'].includes(c.node as string)
        && typeof c.threshold === 'number' && Number.isFinite(c.threshold) && c.threshold >= 0 && c.threshold <= 3))
      || (Object.hasOwn(o, 'vaeTile') && !(Number.isSafeInteger(o.vaeTile) && (o.vaeTile as number) >= 256 && (o.vaeTile as number) <= 4096 && (o.vaeTile as number) % 64 === 0))) {
      invalid('options', 'Invalid options.', 'Use one attention backend, listed choices, a cache threshold in [0, 3] and a VAE tile of 256–4096 in steps of 64.');
    }
  }
  const schedule = (s: unknown): s is number[] => Array.isArray(s) && s.length >= 2 && s.length <= 151 && s.every(v => typeof v === 'number' && Number.isFinite(v) && v >= 0 && v <= 1000)
    && s.every((v, n) => n === 0 || v < s[n - 1]) && s[s.length - 1] === 0;
  const s = input.sigmas;
  if (s !== undefined && !(schedule(s) && s.length === (input.steps as number) + 1)) {
    invalid('sigmas', 'Invalid sigmas.', 'Supply steps + 1 finite values, strictly descending and ending at 0.');
  }
  if (Object.hasOwn(input, 'previewOnly') && input.previewOnly !== true) invalid('previewOnly', 'Invalid preview-only flag.', 'Use true or omit the field.');
  if (Object.hasOwn(input, 'imageFormat') && !['png', 'webp'].includes(input.imageFormat as string)) invalid('imageFormat', 'Invalid image format.', 'Use png or webp.');
  if (Object.hasOwn(input, 'imageCompression') && !(Number.isInteger(input.imageCompression) && (input.imageCompression as number) >= 0 && (input.imageCompression as number) <= 100)) invalid('imageCompression', 'Invalid image compression.', 'Use an integer from 0 to 100.');
  if (Object.hasOwn(input, 'exactSize')) {
    const e = input.exactSize as { width?: unknown; height?: unknown } | null;
    const fits = (edge: unknown, canvas: unknown) => Number.isInteger(edge) && (edge as number) >= 16 && (edge as number) % 2 === 0
      && (canvas as number) >= (edge as number) && (canvas as number) - (edge as number) < 64;
    if (!e || typeof e !== 'object' || Object.keys(e).length !== 2 || !fits(e.width, input.width) || !fits(e.height, input.height)) {
      invalid('exactSize', 'Invalid exact output size.', 'Use an even width and height, less than 64 pixels below the rendered size.');
    }
  }
  if (Object.hasOwn(input, 'upscaleModel') && (!Object.hasOwn(input, 'inputResize') || !safeComfyModel(input.upscaleModel))) invalid('upscaleModel', 'Invalid upscale model.', 'Use a listed upscale model together with inputResize.');
  if (Object.hasOwn(input, 'refine')) {
    const r = input.refine;
    const edge = (v: unknown) => Number.isSafeInteger(v) && (v as number) >= 8 && (v as number) <= 8192 && (v as number) % familyGrid === 0;
    const tiledOK = (v: unknown) => isRecord(v) && Object.keys(v).length === 3 && edge(v.tileWidth) && edge(v.tileHeight) && Number.isSafeInteger(v.overlap) && (v.overlap as number) >= 0 && (v.overlap as number) % 8 === 0 && (v.overlap as number) < Math.min(v.tileWidth as number, v.tileHeight as number);
    if (!isRecord(r) || Object.keys(r).some(k => !['width', 'height', 'denoise', 'upscaleModel', 'sigmas', 'tiled'].includes(k)) || !edge(r.width) || !edge(r.height) || (Object.hasOwn(r, 'tiled') && !tiledOK(r.tiled))
      || (r.width as number) * (r.height as number) > 16_777_216 || !(typeof r.denoise === 'number' && r.denoise > 0 && r.denoise <= 1)
      || (Object.hasOwn(r, 'upscaleModel') && !safeComfyModel(r.upscaleModel)) || Object.hasOwn(r, 'sigmas') !== (s !== undefined) || (Object.hasOwn(r, 'sigmas') && !schedule(r.sigmas))) {
      invalid('refine', 'Invalid refine pass.', 'Supply aligned width/height (at most 16,777,216 pixels), denoise in (0, 1], an optional listed upscale model, sigmas exactly when the first pass has them, and tiled {tileWidth, tileHeight, overlap} aligned to 8 with overlap below the tile.');
    }
  }
  if (Object.hasOwn(input, 'multiPass') && !isMultiPassBlock(input.multiPass, s !== undefined)) invalid('multiPass', 'Invalid multi-pass block.', 'Supply {passes 2..6 including the first, steps 1..150, denoise 0.05..0.95} and sigmas (steps + 1 values) exactly when the first pass has them.');
  if (Object.hasOwn(input, 'imageReference')) {
    const r = input.imageReference;
    if (input.diffusion !== undefined
      || !isRecord(r) || Object.keys(r).length !== 2
      || !safeComfyModel(r.visionModel)
      || !Array.isArray(r.images) || r.images.length < 1 || r.images.length > 4
      || r.images.some(e => !isRecord(e) || Object.keys(e).length !== 2 || !safeModel(e.image)
        || !(typeof e.strength === 'number' && Number.isFinite(e.strength) && e.strength >= 0 && e.strength <= 1))) {
      invalid('imageReference', 'Invalid image reference.', 'Supply {visionModel, images: [{image, strength in [0, 1]}] x 1..4} on a checkpoint (SDXL) family; split-loader families use their native image paths (input image, video references).');
    }
  }
  // PR13 stage 1 — the closed regions grammar (mirror of jobs.rs compile): 1..8 entries,
  // EXACTLY one locator per entry, a non-empty prompt, the optional weight/order. The
  // NaN guard: an empty array refuses by the 1..8 law, and the compile can never fully
  // block a row — the base conditioning covers the whole image and every region is an
  // ADDITIONAL entry (the stock sampler's weighted average keeps every pixel's row alive).
  if (Object.hasOwn(input, 'regions')) {
    const regions = input.regions;
    const problem = (() => {
      if (!Array.isArray(regions)) return 'regions must be an array of 1..8 entries';
      if (regions.length < 1 || regions.length > maxRegions) return `regions must hold 1..${maxRegions} entries`;
      // Red-team C1 — the invoke weight cap is ROW-LEVEL: the row's mechanism routes
      // every entry through the invoke arm when any entry says "invoke", so the
      // fp16-overflow cap binds every entry's weight, not just the invoke-styled one.
      const rowHasInvoke = regions.some(r => isRecord(r) && r.style === 'invoke');
      for (const [index, entry] of regions.entries()) {
        if (!isRecord(entry)) return `regions[${index}] must be an object`;
        if (Object.keys(entry).some(k => !['mask', 'area', 'prompt', 'weight', 'order', 'style'].includes(k))) return `regions[${index}] carries an unknown key; the closed set is mask|area (exactly one), prompt, weight?, order?, style?`;
        const hasMask = Object.hasOwn(entry, 'mask');
        const hasArea = Object.hasOwn(entry, 'area');
        if (hasMask === hasArea) return `regions[${index}] needs exactly one locator: mask or area, never both and never neither`;
        if (hasMask && !isUploadedMask(String(entry.mask))) return `regions[${index}].mask must name a mask uploaded into deas-masks/`;
        if (hasArea) {
          const a = entry.area;
          if (!isRecord(a) || Object.keys(a).length !== 4 || !['x', 'y', 'width', 'height'].every(k =>
            Object.hasOwn(a, k) && typeof a[k] === 'number' && Number.isFinite(a[k]) && (a[k] as number) >= 0 && (a[k] as number) <= 1)) {
            return `regions[${index}].area needs {x,y,width,height} as finite fractions 0..1`;
          }
          if (!((a.width as number) > 0 && (a.height as number) > 0)) return `regions[${index}].area width/height must be greater than 0`;
          if ((a.x as number) + (a.width as number) > 1 || (a.y as number) + (a.height as number) > 1) return `regions[${index}].area x + width and y + height stay within 1`;
        }
        const prompt = entry.prompt;
        if (typeof prompt !== 'string' || prompt.length === 0 || prompt.length > 16384 || prompt.includes('\u0000')) {
          return `regions[${index}].prompt must be a non-empty string of at most 16384 UTF-16 units without NUL`;
        }
        if (Object.hasOwn(entry, 'weight') && !(typeof entry.weight === 'number' && Number.isFinite(entry.weight) && entry.weight >= 0 && entry.weight <= 10)) {
          return `regions[${index}].weight must be a finite number 0..=10`;
        }
        if (Object.hasOwn(entry, 'order') && !(Number.isSafeInteger(entry.order) && (entry.order as number) >= 0)) {
          return `regions[${index}].order must be an integer >= 0 (a tie-break only)`;
        }
        // PR13 stage 2 leg A — the per-entry `style`: the closed vocabulary and the
        // mask-shaped law (an area locator beside "invoke" refuses HERE, the mirror of
        // jobs.rs/fill_plane's laws).
        if (Object.hasOwn(entry, 'style')) {
          if (entry.style !== 'stock' && entry.style !== 'invoke') return `regions[${index}].style must be "stock" or "invoke"`;
          if (entry.style === 'invoke' && hasArea) return `regions[${index}]: style "invoke" is mask-shaped - area locators stay stock-only`;
        }
        // PR13 stage 2 leg B — the MEASURED invoke weight cap (mirror of jobs.rs
        // INVOKE_WEIGHT_CAP / fill_plane's door arm), ROW-LEVEL (red-team C1): the
        // row's mechanism routes every entry through the invoke arm when any entry
        // says "invoke", so above 2.0 the scaled region conditioning overflows the
        // model's fp16 activations mid-denoise and the row renders BLACK (measured).
        // Refuse BY NAME, never silently clamp. The weight law above already refused
        // anything outside 0..=10, so a weight reaching here is finite and in range.
        if (rowHasInvoke && Object.hasOwn(entry, 'weight') && typeof entry.weight === 'number' && entry.weight > 2) {
          return `regions[${index}].weight: style "invoke" caps weight at 2.0 - above it the model's fp16 activations overflow and the row renders black (measured); ${entry.style === 'invoke' ? 'use style "stock" for stronger regional blending (weight up to 10)' : "the row's invoke arm routes every entry through the invoke node, so this cap binds it too - the whole row must go stock to carry a heavier weight"}`;
        }
      }
      // PR13 stage 2 leg A — the row is ONE mechanism: an explicit "stock" beside an
      // "invoke" refuses (the mirror of the native compilers' mixed-row law).
      if (regions.some(r => isRecord(r) && r.style === 'invoke') && regions.some(r => isRecord(r) && r.style === 'stock')) {
        return 'regions: style is per-row in this build - an explicit "stock" entry beside an "invoke" entry refuses; give the whole row one style';
      }
      return null;
    })();
    if (problem) invalid('regions', problem, 'Supply 1..8 {mask|area (exactly one), prompt, weight?, order?, style?} entries; the global positive owns the background and the negative stays image-wide.');
  }
  // PR13 stage 2 leg B — the invoke-style wall, widened (mirror of jobs.rs compile +
  // fill_plane's door): style:"invoke" regions compile to the DaSiWa pack's per-family
  // invoke node (anima → DaSiWaRegionalAnimaPrompting, krea-2 → DaSiWaRegionalKrea2Prompting,
  // sdxl → DaSiWaRegionalSdxlPrompting), each porting InvokeAI's boolean cross-attention mask
  // onto its own DiT. The three ported families are admitted; every other family refuses. The
  // mechanism is family-specific, so the wall keys off the row's OWN family id — the explicit
  // `family` or the `diffusion.family` seat; the clipType fallback cannot prove a family
  // (`stable_diffusion` is shared), so a row that names no family refuses too, with the law
  // named.
  if (Array.isArray(input.regions) && (input.regions as readonly Record<string, unknown>[]).some(r => isRecord(r) && r.style === 'invoke')) {
    // PR13 stage 2 leg A red-team — the invoke arm's refine walls (mirror of jobs.rs +
    // fill_plane's door): invoke regional masking is FULL-FRAME, and the ported token grid
    // derives from the mask's aspect. The tiled wall fires BEFORE the family law below (the
    // door's order): today anima IS temporal-latent (compileRecipe's recipe check would refuse
    // tiled refine there), and the row's own style choice is the law it violated.
    const refine = isRecord(input.refine) ? input.refine : undefined;
    if (refine && Object.hasOwn(refine, 'tiled')) {
      invalid('regions', 'style "invoke" regional masking is full-frame - refine.tiled slices the frame into tiles and the regional mask cannot follow them', 'Drop refine.tiled (the refine pass runs untiled) or use style "stock".');
    }
    const namedFamily = typeof input.family === 'string' ? input.family : (isRecord(input.diffusion) && typeof input.diffusion.family === 'string' ? input.diffusion.family : undefined);
    if (namedFamily !== 'anima' && namedFamily !== 'krea-2' && namedFamily !== 'sdxl') {
      invalid('regions', `style "invoke" is admitted on the anima, krea-2 and sdxl families only (each family compiles to its own ported InvokeAI cross-attention node); this row names ${namedFamily ?? 'no family'}`, 'Give the row an admitted family (anima, krea-2 or sdxl) or use style "stock".');
    }
    // The aspect wall (the door's twin, after the family law): a refine whose width/height
    // aspect differs from the row canvas can pick the transposed factor pair and misalign
    // every region silently. Row facts only — the mask's OWN aspect wall is client-side (the
    // companion script's geometry wall; the door cannot stat mask bytes cheaply).
    if (refine && typeof refine.width === 'number' && typeof refine.height === 'number'
      && refine.width * (input.height as number) !== (input.width as number) * refine.height) {
      invalid('regions', `style "invoke" derives the token grid from the mask's aspect - this row's refine (${refine.width}x${refine.height}) does not keep the canvas aspect (${input.width}x${input.height})`, 'Use a refine that keeps the canvas aspect, or style "stock".');
    }
  }
  if (Object.hasOwn(input, 'nativeImageReference')) {
    const r = input.nativeImageReference;
    if (Object.hasOwn(input, 'imageReference') || !isRecord(d)
      || !isRecord(r) || (Object.keys(r).length !== 2
        // MD-12: the bag additionally admits `resolution` (integer 0..4096, the core node's
        // own min/max) on qwen-image-2.1 rows - the mirror of jobs.rs's native bag law.
        && !(Object.keys(r).length === 3 && Object.hasOwn(r, 'resolution')
          && r.method === 'qwen-image-2.1'
          && typeof r.resolution === 'number' && Number.isInteger(r.resolution)
          && r.resolution >= 0 && r.resolution <= 4096))
      || !((r.method === 'qwen-image-2.1' && d.clipType === 'qwen_image')
        || (r.method === 'krea-2' && d.clipType === 'krea2') || (r.method === 'moss-image' && d.clipType === 'moss_image') || (r.method === 'minimax-h3' && d.clipType === 'minimax'))
      || !Array.isArray(r.images) || r.images.length < 1 || r.images.length > nativeImageReferenceLimit(r.method as string) || !Array.from(r.images).every(safeModel)
      || (r.method === 'qwen-image-2.1' && (canvas.width % 32 !== 0 || canvas.height % 32 !== 0))) {
      invalid('nativeImageReference', 'Invalid native image reference.', 'Use 1..4 safe image names (1..16 for qwen-image-2.1, 1..8 for minimax-h3) and a method matching the diffusion encoder: qwen-image-2.1/qwen_image, krea-2/krea2, moss-image/moss_image or minimax-h3/minimax. Qwen dimensions must be aligned to 32. An optional integer resolution 0..4096 rides qwen-image-2.1 rows only.');
    }
  }
  const modes = input.nameStages;
  if (modes !== undefined && (!Array.isArray(modes) || !modes.length || modes.length > namingStages.length || !modes.every(k => namingStages.includes(k)))) {
    invalid('nameStages', 'Invalid upscale naming options.', 'Choose a supported upscale mode.');
  }
  const prefix = input.outputPrefix;
  if (!safeOutputPrefix(prefix) || ((input.refine !== undefined || input.multiPass !== undefined) && !safeOutputPrefix(`${prefix}_original`))) invalid('outputPrefix', 'Unsafe output prefix.', 'Use a relative output path of at most 512 ASCII characters, with safe segments of at most 180 characters, including the _original suffix when refining.');
  return input as unknown as DiagnosticImageIntentV1;
}

/** Pure compilation only: allowlists must be verified by the caller, not user declarations. */
export function compileRecipe(input: unknown, verified: unknown, models:readonly LocalModel[]=[]): CompiledRecipe {
  const intent = validateIntent(input);
  const canvas = conditioningCanvas(input as Record<string, unknown>);
  if(intent.componentOverrides!==undefined&&!isComponentOverrides(intent.componentOverrides))throw new RecipeCompileError('INVALID_INTENT','componentOverrides','Invalid component override flags.','Supply the four boolean slot flags.');
  if (!isRecord(verified) || ['faceRefineStill','deropeKeepBackground','h3LatentSharpness','h3LowVramTiling','h3RegenerateOriginal','h3RegenerateTuning','h3RegenerateTemporal','h3RegenerateStart','rtxDiskOutput'].some(k=>verified[k]!==undefined&&typeof verified[k]!=='boolean') || !['nodes', 'checkpoints', 'samplers', 'schedulers'].every(key =>
    Object.hasOwn(verified, key) && Array.isArray(verified[key]) && Array.from(verified[key]).every((v: unknown) => typeof v === 'string' && v.length > 0))) {
    throw new RecipeCompileError('INVALID_ALLOWLIST', 'allowlist', 'Explicit capability/model lists are required.', 'Supply all four string arrays from a verified backend probe.');
  }
  const allowlist = verified as unknown as RecipeAllowlist;
  if (intent.wildcard&&!allowlist.nodes.includes(wildcardNode)) throw new RecipeCompileError('MISSING_CAPABILITY',wildcardNode,'Wildcard plugin is unavailable.','Install the DaSiWa node pack or disable wildcards.');
  const d = intent.diffusion;
  // Family-declared recipe points (latent node, zeroed negative, sampling patch); unknown architectures keep the plain graph.
  const recipeList = families as unknown as { id?: string; clipType?: string; temporalLatent?: boolean; latent?: string; negative?: string; patch?: { node: string; shift?: number }; sigmaNode?: string; encodeNode?: string; condNode?: { node: string; latent: number } }[];
  const recipe = recipeList.find(f => f.id === intent.family) ?? recipeList.find(f => f.id === d?.family) ?? recipeList.find(f => d !== undefined && f.clipType === d.clipType);
  if (recipe?.temporalLatent && intent.refine?.tiled) throw new RecipeCompileError('INVALID_INTENT', 'refine.tiled', 'Tiled diffusion does not support temporal latent families.', 'Disable tiled refine for the selected family.');
  const loras = intent.loras ?? [];
  if (intent.animaLoraRemap&&(d?.clipType!=='stable_diffusion'||(intent.family??d.family)!=='anima'||(d.family!==undefined&&d.family!=='anima'))) throw new RecipeCompileError('INVALID_INTENT','animaLoraRemap','Anima LoRA compatibility requires an Anima image model.','Select Anima or turn the compatibility option off.');
  const loraLoader = intent.animaLoraRemap ? animaLoraNode : 'LoraLoader';
  if (isGguf(intent.checkpoint) && !d) throw new RecipeCompileError('INVALID_INTENT','checkpoint','GGUF requires a diffusion recipe with separate text encoder and VAE.','Select a compatible split-model family.');
  if (d && isGguf(d.vae)) throw new RecipeCompileError('INVALID_INTENT','diffusion.vae','GGUF VAE is unsupported.','Select a supported VAE file.');
  if (loras.some(l => !/\.safetensors$/i.test(l.name))) throw new RecipeCompileError('INVALID_INTENT','loras','LoRA files must be safetensors; GGUF LoRA is unsupported.','Select a safetensors LoRA.');
  if (isGguf(intent.checkpoint) && loras.length) throw new RecipeCompileError('INVALID_INTENT','loras','LoRA on a GGUF base is not proven.','Remove the LoRA or select a non-GGUF base.');
  const o = intent.options ?? {};
  const tiled = o.vaeTile !== undefined;
  const patches: (readonly [id: string, node: string, inputs: Record<string, string | number | boolean>])[] = [
    ...(o.attention !== undefined ? [['A', 'ModelAttentionBackend', { attention: o.attention }] as const] : []),
    ...(o.sage !== undefined ? [['K', 'PathchSageAttentionKJ', { sage_attention: o.sage }] as const] : []),
    // start/end are the nodes' own defaults.
    ...(o.cache ? [['E', o.cache.node, { reuse_threshold: o.cache.threshold, start_percent: 0.15, end_percent: 0.95, verbose: false }] as const] : []),
    ...(o.compile !== undefined ? [['T', 'TorchCompileModel', { backend: o.compile }] as const] : []),
  ];
  for (const [field, value] of [['attention', o.attention], ['sage', o.sage], ['compile', o.compile]] as const) {
    if (value !== undefined && !allowlist[field]?.includes(value)) throw new RecipeCompileError('MISSING_CAPABILITY', `options.${field}`, 'Choice is not verified on this backend.', 'Select a choice the backend lists.');
  }
  for (const node of [...patches.map(p => p[1]), ...(tiled ? ['VAEDecodeTiled', ...(intent.inputImage !== undefined || intent.refine ? ['VAEEncodeTiled'] : [])] : [])]) {
    if (!allowlist.nodes.includes(node)) throw new RecipeCompileError('MISSING_CAPABILITY', node, 'Option node is unavailable.', 'Install the node pack or turn the option off.');
  }
  // LoraLoaders chain after the loaders; the last one feeds the sampler and both encoders.
  const dual = d?.textEncoder2;
  const chain: Record<string, ApiNode> = d ? {
    C: dual
      ? { class_type: isGguf(d.textEncoder) || isGguf(dual) ? 'DualCLIPLoaderGGUF' : 'DualCLIPLoader', inputs: { clip_name1: d.textEncoder, clip_name2: dual, type: d.clipType } }
      : { class_type: clipLoaderName(d.textEncoder), inputs: { clip_name: d.textEncoder, type: d.clipType } },
    V: { class_type: 'VAELoader', inputs: { vae_name: d.vae } },
  } : {};
  let model: ApiLink = ['1', 0], clip: ApiLink = d ? ['C', 0] : ['1', 1];
  const vae: ApiLink = d ? ['V', 0] : ['1', 2];
  loras.forEach((lora, n) => {
    const id = `L${n + 1}`;
    chain[id] = { class_type: loraLoader, inputs: { model, clip, lora_name: lora.name, strength_model: lora.strength, strength_clip: lora.strength } };
    model = [id, 0]; clip = [id, 1];
  });
  // The Dial Rack takes the model after the last LoRA (jobs.rs::compile).
  const dials = activeDials(intent.dials ?? []);
  if (dials.length) {
    const rack = JSON.stringify(dials.map(row => ({ dial: row.dial, strength: row.strength })));
    chain.DR = { class_type: 'MAIDialRack', inputs: { model, rack } };
    model = ['DR', 0];
  }
  // Patches chain after the LoRAs; compile last so it sees every other patch.
  for (const [id, node, inputs] of patches) {
    chain[id] = { class_type: node, inputs: { ...inputs, model } };
    model = [id, 0];
  }
  // Family-declared sampling patch chains after every model patch, so it sees the final model.
  if (recipe?.patch) {
    chain.M = { class_type: recipe.patch.node, inputs: { shift: recipe.patch.shift ?? 1, model } };
    model = ['M', 0];
  }
  // MOSS Skip Layer Guidance: core Simple SLG patches only the uncond branch (the ComfyUI form of the model's uncond_skip_layers).
  // It chains after the sampling patch so the sigma-based thresholds share the same shift, per the official MOSS ComfyUI README.
  // The id must stay clear of the i2i resize chain's "S" (ImageScale): a shared key let the resize
  // overwrite the SLG entry and leave the sampler's model link on an IMAGE node.
  if (intent.skipLayers) {
    if (!allowlist.nodes.includes('SkipLayerGuidanceDiTSimple')) throw new RecipeCompileError('MISSING_CAPABILITY', 'SkipLayerGuidanceDiTSimple', 'Skip Layer Guidance needs the core Simple SLG node.', 'Update the owned backend or clear skip layers.');
    chain.SLG = { class_type: 'SkipLayerGuidanceDiTSimple', inputs: { model, double_layers: '', single_layers: intent.skipLayers, start_percent: 0.0, end_percent: 1.0 } };
    model = ['SLG', 0];
  }
  // Spatial tiles; the temporal values are the node defaults (used by video VAEs only).
  const tiles: Record<string, number> = tiled ? { tile_size: o.vaeTile!, overlap: 64, temporal_size: 64, temporal_overlap: 8 } : {};
  // Mage-Flow encodes prompt, negative and latent in one node (outputs positive/negative/latent).
  // MiniMax H3 Image's conditioning node carries prompt + canvas and the image latent as output 1;
  // its negative stays the separate zero-out node 3 (family `negative: "zero"`).
  const enc = recipe?.encodeNode;
  const cond = recipe?.condNode;
  const negative: ApiLink = enc ? ['2', 1] : ['3', 0];
  const latent: ApiLink = enc ? ['2', 2] : cond ? ['2', cond.latent] : ['4', 0];
  const result: CompiledRecipe = {
    recipeId: intent.recipeId, version: 1, generationReady: false,
    requiredNodes: [],
    requiredModels: d ? [{ kind: 'diffusionModel', identifier: intent.checkpoint }, { kind: 'textEncoder', identifier: d.textEncoder }, { kind: 'vae', identifier: d.vae }] : [{ kind: 'checkpoint', identifier: intent.checkpoint }],
    graph: {
      '1': d ? { class_type: isGguf(intent.checkpoint) ? 'UnetLoaderGGUF' : 'UNETLoader', inputs: { unet_name: intent.checkpoint, ...(!isGguf(intent.checkpoint) ? { weight_dtype: 'default' } : {}) } } : { class_type: 'CheckpointLoaderSimple', inputs: { ckpt_name: intent.checkpoint } },
      '2': enc
        ? { class_type: enc, inputs: { clip, prompt: intent.positivePrompt, negative_prompt: intent.negativePrompt, width: canvas.width, height: canvas.height, batch_size: 1 } }
        : cond
          ? { class_type: cond.node, inputs: { clip, vae, prompt: intent.positivePrompt, width: canvas.width, height: canvas.height } }
          : { class_type: 'CLIPTextEncode', inputs: { text: intent.positivePrompt, clip } },
      ...(enc ? {} : {
        '3': recipe?.negative === 'zero'
          ? { class_type: 'ConditioningZeroOut', inputs: { conditioning: ['2', 0] } }
          : { class_type: 'CLIPTextEncode', inputs: { text: intent.negativePrompt, clip } },
      }),
      ...(enc || cond ? {} : {
        '4': { class_type: recipe?.latent ?? 'EmptyLatentImage', inputs: { width: canvas.width, height: canvas.height, batch_size: 1 } },
      }),
      '5': { class_type: 'KSampler', inputs: { model, positive: ['2', 0], negative, latent_image: latent, seed: intent.seed, steps: intent.steps, cfg: intent.cfg, sampler_name: intent.sampler, scheduler: intent.scheduler, denoise: 1 } },
      '6': { class_type: tiled ? 'VAEDecodeTiled' : 'VAEDecode', inputs: { samples: ['5', 0], vae, ...tiles } },
      '7': { class_type: 'SaveImage', inputs: { images: ['6', 0], filename_prefix: intent.outputPrefix } },
      ...chain,
      ...(intent.inputImage !== undefined ? { '8': { class_type: 'LoadImage', inputs: { image: intent.inputImage } }, '9': { class_type: 'VAEEncode', inputs: { pixels: ['8', 0], vae } } } : {}),
    },
  };
  // Match KSampler's denoise schedule while keeping the requested number of sampler steps.
  const inputDenoise=intent.denoise??1;
  const scheduleSteps=intent.inputImage&&inputDenoise>0&&inputDenoise<1?Math.floor(intent.steps/inputDenoise):intent.steps;
  if(recipe?.sigmaNode&&!intent.sigmas&&scheduleSteps>10000)throw new RecipeCompileError('INVALID_INPUT','denoise','Derived scheduler steps exceed 10000.','Increase denoise or reduce steps.');
  const scheduleSize=intent.inpaintCrop?{width:intent.inpaintCrop.targetWidth,height:intent.inpaintCrop.targetHeight}:intent.inputResize??intent;
  // Model-fixed schedule: explicit sigmas (ManualSigmas) or a family-declared scheduler node (Flux.2's Flux2Scheduler).
  const schedule: ApiNode | undefined = intent.sigmas
    ? { class_type: 'ManualSigmas', inputs: { sigmas: intent.sigmas.join(', ') } }
    : recipe?.sigmaNode ? { class_type: recipe.sigmaNode, inputs: { steps: scheduleSteps, width: scheduleSize.width, height: scheduleSize.height } } : undefined;
  if (schedule) {
    const graph = result.graph as Record<string, ApiNode>;
    graph.N = { class_type: 'RandomNoise', inputs: { noise_seed: intent.seed } };
    graph.G = { class_type: 'CFGGuider', inputs: { model, positive: ['2', 0], negative: ['3', 0], cfg: intent.cfg } };
    graph.Q = { class_type: 'KSamplerSelect', inputs: { sampler_name: intent.sampler } };
    graph.Z = schedule;
    graph['5'] = { class_type: 'SamplerCustomAdvanced', inputs: { noise: ['N', 0], guider: ['G', 0], sampler: ['Q', 0], sigmas: ['Z', 0], latent_image: latent } };
    if(recipe?.sigmaNode&&!intent.sigmas&&intent.inputImage&&inputDenoise<1){graph.ZD={class_type:'SplitSigmas',inputs:{sigmas:['Z',0],step:intent.denoise===0?intent.steps:scheduleSteps-intent.steps}};graph['5']={...graph['5'],inputs:{...graph['5'].inputs,sigmas:['ZD',1]}};}
  }
  if (intent.imageReference) {
    // Core ReVision chain: each reference picture's CLIP-vision features blended into the positive conditioning.
    const graph = result.graph as Record<string, ApiNode>;
    graph.CV = { class_type: 'CLIPVisionLoader', inputs: { clip_name: intent.imageReference.visionModel } };
    let cond: [string, number] = ['2', 0];
    intent.imageReference.images.forEach((ref, i) => {
      graph[`RI${i}`] = { class_type: 'LoadImage', inputs: { image: ref.image } };
      graph[`CE${i}`] = { class_type: 'CLIPVisionEncode', inputs: { clip_vision: ['CV', 0], image: [`RI${i}`, 0] } };
      graph[`UC${i}`] = { class_type: 'unCLIPConditioning', inputs: { conditioning: cond, clip_vision_output: [`CE${i}`, 0], strength: ref.strength, noise_augmentation: 0 } };
      cond = [`UC${i}`, 0];
    });
    for (const [id, node] of Object.entries(graph)) {
      const p = node.inputs.positive;
      if (Array.isArray(p) && p[0] === '2' && p[1] === 0) graph[id] = { ...node, inputs: { ...node.inputs, positive: cond } };
    }
  }
  if (intent.inputImage !== undefined) {
    const graph = result.graph as Record<string, ApiNode>;
    const r = intent.inputResize;
    // Layers are pasted in source pixels, so they come before any resize and stay under an inpaint composite.
    // shortcut: pasted opaque (alpha ignored); feed LoadImage's inverted mask when cut-outs matter.
    let base: ApiLink = ['8', 0];
    (intent.inputLayers ?? []).forEach((l, n) => {
      graph[`I${n}`] = { class_type: 'LoadImage', inputs: { image: l.image } };
      graph[`R${n}`] = { class_type: 'ImageScale', inputs: { image: [`I${n}`, 0], upscale_method: 'lanczos', width: l.width, height: l.height, crop: 'disabled' } };
      graph[`B${n}`] = { class_type: 'ImageCompositeMasked', inputs: { destination: base, source: [`R${n}`, 0], x: l.x, y: l.y, resize_source: false } };
      base = [`B${n}`, 0];
    });
    graph['9'] = { class_type: 'VAEEncode', inputs: { pixels: base, vae } };
    if (r) {
      let scaled = base;
      if (intent.upscaleModel) {
        graph.UL = { class_type: 'UpscaleModelLoader', inputs: { model_name: intent.upscaleModel } };
        graph.UM = { class_type: 'ImageUpscaleWithModel', inputs: { upscale_model: ['UL', 0], image: base } };
        scaled = ['UM', 0];
      }
      graph.S = { class_type: 'ImageScale', inputs: { image: scaled, upscale_method: 'lanczos', width: r.width, height: r.height, crop: r.crop } };
      if (r.pad) graph.P = { class_type: 'ImagePadForOutpaint', inputs: { image: ['S', 0], ...r.pad, feathering: 0 } };
      graph['9'] = { class_type: 'VAEEncode', inputs: { pixels: [r.pad ? 'P' : 'S', 0], vae } };
    }
    if (tiled) graph['9'] = { class_type: 'VAEEncodeTiled', inputs: { ...graph['9'].inputs, ...tiles } };
    delete graph['4'];
    graph['5'] = { ...graph['5'], inputs: { ...graph['5'].inputs, latent_image: ['9', 0], ...(intent.sigmas ? {} : { denoise: intent.denoise! }) } };
    if (intent.inputMask) {
      // Only the painted area is resampled, then composited onto the untouched source pixels.
      graph.W = { class_type: 'LoadImageMask', inputs: { image: intent.inputMask, channel: 'red' } };
      let mask:ApiLink=['W',0],noiseMask:ApiLink=mask,decoded:ApiLink=['6',0];
      if(intent.maskBlur){
        graph.MI={class_type:'MaskToImage',inputs:{mask}};
        graph.MB={class_type:'ImageBlur',inputs:{image:['MI',0],blur_radius:intent.maskBlur,sigma:1}};
        graph.BM={class_type:'ImageToMask',inputs:{image:['MB',0],channel:'red'}};
        mask=['BM',0];noiseMask=mask;
      }
      const c=intent.inpaintCrop;
      if(c){
        const {x,y,width,height,targetWidth,targetHeight}=c;
        graph.IC={class_type:'ImageCrop',inputs:{image:base,x,y,width,height}};
        graph.IS={class_type:'ImageScale',inputs:{image:['IC',0],upscale_method:'lanczos',width:targetWidth,height:targetHeight,crop:'disabled'}};
        graph['9']={...graph['9'],inputs:{...graph['9'].inputs,pixels:['IS',0]}};
        graph.MC={class_type:'CropMask',inputs:{mask,x,y,width,height}};
        graph.CI={class_type:'MaskToImage',inputs:{mask:['MC',0]}};
        graph.MS={class_type:'ImageScale',inputs:{image:['CI',0],upscale_method:'bilinear',width:targetWidth,height:targetHeight,crop:'disabled'}};
        graph.NM={class_type:'ImageToMask',inputs:{image:['MS',0],channel:'red'}};
        graph.IR={class_type:'ImageScale',inputs:{image:['6',0],upscale_method:'lanczos',width,height,crop:'disabled'}};
        noiseMask=['NM',0];mask=['MC',0];decoded=['IR',0];
      }
      graph.X = { class_type: 'SetLatentNoiseMask', inputs: { samples: ['9', 0], mask: noiseMask } };
      graph.Y = { class_type: 'ImageCompositeMasked', inputs: { destination: base, source: decoded, x: c?.x??0, y: c?.y??0, resize_source: false, mask } };
      graph['5'] = { ...graph['5'], inputs: { ...graph['5'].inputs, latent_image: ['X', 0] } };
      graph['7'] = { ...graph['7'], inputs: { ...graph['7'].inputs, images: ['Y', 0] } };
    }
  }
  // PR13 stage 1 — REGIONAL PROMPTING, THE ADDITIVE LAW (mirror of jobs.rs, M3: this arm sits
  // AFTER the inputImage/inpaint arm exactly as it does in the native compiler): the stock Set
  // nodes copy every entry and OVERWRITE the area/mask/strength keys (list length preserved),
  // so a SERIAL chain is not the shape the documented law names; this arm keeps the BASE entry
  // (the row's current positive anchor) UNTOUCHED, gives every region its own CLIPTextEncode
  // (the same clip source the base encode uses) into its own Set node, and joins them with
  // ConditioningCombine — list concatenation — folding left. The sampler then weighs every
  // entry per pixel: at strength s a region blends with the base as (base·1 + region·s)/(1+s),
  // 50/50 at s=1, and where no region covers, base only.
  // THE ORIGIN LAW: the arm runs AFTER the ReVision walk and BEFORE the refine clone — the
  // refine pass's RG/R5 clones inherit the combined head, and the nativeImageReference walk
  // (AFTER this arm) still re-homes the base entry's own ["2",0] conditioning input (this
  // arm's re-home walk touches `positive` links ONLY), keeping a QI row's anchor AND its
  // regions. The base entry is the anchor: node "2"'s output on every row without a ReVision
  // blend; the unCLIP head where one ran. Node ids live in an unused namespace: RX0..RX7
  // (region encodes), RY0..RY7 (combines), RG0..RG7 (set nodes), RM0..RM7 (mask loaders) —
  // RG alone is the refine clone's and is never reused.
  if (intent.regions) {
    const graph = result.graph as Record<string, ApiNode>;
    // The order-stable sequence (DEAS-defined semantics): ascending `order`, stable on ties
    // in row order — the same comparator the native compiler's sort_by_key applies.
    const ordered = intent.regions
      .map((region, n) => ({ n, region }))
      .sort((a, b) => (a.region.order ?? 0) - (b.region.order ?? 0) || a.n - b.n);
    const anchor: ApiLink = schedule
      ? graph.G.inputs.positive as ApiLink
      : graph['5'].inputs.positive as ApiLink;
    // The region encodes follow the SAME clip source the base encode uses: node "2"'s clip
    // input IS the row's final text-encoder chain (the wildcard leg re-homes node "2"'s TEXT
    // only, never its clip).
    const clip: ApiLink = graph['2'].inputs.clip as ApiLink;
    // PR13 stage 2 — the arm is ONE mechanism per row: when any entry names style
    // "invoke" (the mixed row already refused in validateIntent), the DaSiWa pack's
    // per-family invoke node replaces the ConditioningSet* chain entirely.
    const invoke = intent.regions.some(region => region.style === 'invoke');
    if (invoke) {
      // THE INVOKE ARM (leg B, mirror of jobs.rs): the regions compile to the DaSiWa pack's
      // per-family invoke node — anima → DaSiWaRegionalAnimaPrompting, krea-2 →
      // DaSiWaRegionalKrea2Prompting, sdxl → DaSiWaRegionalSdxlPrompting — each the ported
      // InvokeAI boolean cross-attn mask for its own DiT. The wall in validateIntent has
      // already guaranteed the row's family is one of the three (the explicit `family` or the
      // `diffusion.family` seat), and the invoke input surface is identical across the three
      // nodes, so ONLY the class_type branches here — byte-identical to jobs.rs's branch (the
      // differential harness pins it). The node merges the base entry + every region entry into
      // ONE conditioning, patches the model clone's even-block cross-attention, and emits
      // (MODEL, CONDITIONING). The re-home
      // law is the stage-1 one, widened: every `positive` link still at the anchor follows the
      // node's CONDITIONING output and every `model` link still at the anchor follows the node's
      // MODEL output — the refine clones (created AFTER this arm) inherit both, so the second
      // pass samples them like the first. The walk runs BEFORE the node is inserted (the node's
      // own model input is the anchor link; walking first keeps it from re-homing onto itself),
      // and it touches `positive`/`model` links ONLY — the nativeImageReference walk (AFTER this
      // arm) still re-homes the base entry's own ["2",0] conditioning input to ["QI",0]. Node id
      // RN0 is new and collides with nothing the graph emits.
      const anchorModel: ApiLink = schedule
        ? graph.G.inputs.model as ApiLink
        : graph['5'].inputs.model as ApiLink;
      for (const [id, node] of Object.entries(graph)) {
        const p = node.inputs.positive;
        const m = node.inputs.model;
        const positive = Array.isArray(p) && p[0] === anchor[0] && p[1] === anchor[1];
        const model = Array.isArray(m) && m[0] === anchorModel[0] && m[1] === anchorModel[1];
        if (positive || model) {
          const inputs = { ...node.inputs };
          if (positive) inputs.positive = ['RN0', 1] as ApiLink;
          if (model) inputs.model = ['RN0', 0] as ApiLink;
          graph[id] = { ...node, inputs };
        }
      }
      const inputs: Record<string, string | number | boolean | ApiLink> = { model: anchorModel, conditioning: anchor };
      ordered.forEach(({ region }, position) => {
        // The region's own encode: its prompt text on the row's clip chain.
        const encode = `RX${position}`;
        graph[encode] = { class_type: 'CLIPTextEncode', inputs: { text: region.prompt, clip } };
        // The region mask rides the inpaint mask law: red channel, deas-masks/ placement. The
        // invoke mechanism is mask-shaped: validation refused every area locator beside style
        // "invoke", so every region entry carries its mask here.
        const load = `RM${position}`;
        graph[load] = { class_type: 'LoadImageMask', inputs: { image: region.mask as string, channel: 'red' } };
        // The weight rides the row's own number representation (the stock arm's convention:
        // an absent weight is the stock integer 1, byte-parity pinned by the differential).
        const slot = position + 1;
        inputs[`conditioning_${slot}`] = [encode, 0];
        inputs[`mask_${slot}`] = [load, 0];
        inputs[`strength_${slot}`] = region.weight ?? 1;
      });
      // Leg B — the family's OWN port node, computed the same way the wall reads it
      // (`intent.family` first, then the `diffusion.family` seat). The wall guarantees the
      // family is one of the three; the fallthrough stays anima, exactly as jobs.rs's match.
      const invokeFamily = typeof intent.family === 'string'
        ? intent.family
        : (d && typeof d.family === 'string' ? d.family : undefined);
      const rnClass = invokeFamily === 'krea-2' ? 'DaSiWaRegionalKrea2Prompting'
        : invokeFamily === 'sdxl' ? 'DaSiWaRegionalSdxlPrompting'
          : 'DaSiWaRegionalAnimaPrompting';
      graph.RN0 = { class_type: rnClass, inputs };
    } else {
      // The base entry stays UNTOUCHED: the fold starts from the anchor itself.
      let head: ApiLink = anchor;
      ordered.forEach(({ region }, position) => {
        // The region's own encode: its prompt text on the row's clip chain.
        const encode = `RX${position}`;
        graph[encode] = { class_type: 'CLIPTextEncode', inputs: { text: region.prompt, clip } };
        const id = `RG${position}`;
        // The weight rides the row's own number representation: an absent weight is the stock
        // integer 1 (the native mirror's `json!(1)`). Byte-parity of the weight holds for the
        // default and for integer-valued weights; an explicit float rides the row's own
        // representation through both compilers (semantic parity only — JS renders 1.0 as 1,
        // the native compiler keeps the row's 1.0).
        const weight = region.weight ?? 1;
        if (region.mask !== undefined) {
          // The region mask rides the inpaint mask law: red channel, deas-masks/ placement.
          graph[`RM${position}`] = { class_type: 'LoadImageMask', inputs: { image: region.mask, channel: 'red' } };
          graph[id] = { class_type: 'ConditioningSetMask', inputs: { conditioning: [encode, 0], mask: [`RM${position}`, 0], strength: weight, set_cond_area: 'default' } };
        } else if (recipe?.temporalLatent) {
          // The stock area node's four fractions cannot index a temporal family's 3-D latent; its video
          // twin keeps six. Not a mask of the box: the model would draw the region over the whole canvas.
          const area = region.area!;
          graph[id] = { class_type: 'ConditioningSetAreaPercentageVideo', inputs: { conditioning: [encode, 0], width: area.width, height: area.height, temporal: 1, x: area.x, y: area.y, z: 0, strength: weight } };
        } else {
          const area = region.area as { readonly x: number; readonly y: number; readonly width: number; readonly height: number };
          graph[id] = { class_type: 'ConditioningSetAreaPercentage', inputs: { conditioning: [encode, 0], width: area.width, height: area.height, x: area.x, y: area.y, strength: weight } };
        }
        // The join: list concatenation, folded left — every region is an ADDITIONAL entry.
        const join = `RY${position}`;
        graph[join] = { class_type: 'ConditioningCombine', inputs: { conditioning_1: head, conditioning_2: [id, 0] } };
        head = [join, 0];
      });
      // The ReVision-walk pattern: every `positive` link still at the anchor follows the
      // combined head. It applies for a single region too — one region is still a re-home.
      for (const [id, node] of Object.entries(graph)) {
        const p = node.inputs.positive;
        if (Array.isArray(p) && p[0] === anchor[0] && p[1] === anchor[1]) graph[id] = { ...node, inputs: { ...node.inputs, positive: head } };
      }
    }
  }
  applyMultiPass(result.graph as Record<string, ApiNode>, intent.multiPass, intent.seed, intent.outputPrefix);
  if (intent.multiPass && !intent.refine) {
    const graph = result.graph as Record<string, ApiNode>;
    graph.PG = { class_type: 'DEAS_ImagePostprocessGate', inputs: { baseline: ['B7', 0], image: graph['7'].inputs.images } };
    graph['7'] = { ...graph['7'], inputs: { ...graph['7'].inputs, images: ['PG', 0] } };
  }
  if (intent.refine) {
    const graph = result.graph as Record<string, ApiNode>;
    const r = intent.refine;
    let image = graph['7'].inputs.images as ApiLink;
    graph.B7 ??= { ...graph['7'], inputs: { ...graph['7'].inputs, filename_prefix: `${intent.outputPrefix}_original` } };
    if (r.upscaleModel) {
      graph.RL = { class_type: 'UpscaleModelLoader', inputs: { model_name: r.upscaleModel } };
      graph.RU = { class_type: 'ImageUpscaleWithModel', inputs: { upscale_model: ['RL', 0], image } };
      image = ['RU', 0];
    }
    // The first pass always ends at width×height; a same-size lanczos pass would only resample.
    if (r.upscaleModel || r.width !== intent.width || r.height !== intent.height) {
      graph.RS = { class_type: 'ImageScale', inputs: { image, upscale_method: 'lanczos', width: r.width, height: r.height, crop: 'disabled' } };
      image = ['RS', 0];
    }
    graph.RE = { class_type: tiled ? 'VAEEncodeTiled' : 'VAEEncode', inputs: { pixels: image, vae, ...tiles } };
    // Tiled: the refine sampler gets the model through the tiling patch (its own guider on the sigmas path); the first pass keeps the plain model.
    // A guided first pass (custom sigmas or a family scheduler) has no `model`/`denoise` input to reuse.
    const guided = !!r.sigmas || !!recipe?.sigmaNode;
    let guider: ApiLink = ['G', 0], model = (guided ? graph.G : graph['5']).inputs.model as ApiLink;
    if (r.tiled) {
      graph.RT = { class_type: 'DaSiWaTiledDiffusion', inputs: { model, tile_width: r.tiled.tileWidth, tile_height: r.tiled.tileHeight, overlap: r.tiled.overlap } };
      model = ['RT', 0];
      if (guided) { graph.RG = { ...graph.G, inputs: { ...graph.G.inputs, model } }; guider = ['RG', 0]; }
    }
    graph.R5 = guided
      ? { class_type: 'SamplerCustomAdvanced', inputs: { noise: ['N', 0], guider, sampler: ['Q', 0], sigmas: r.sigmas ? ['RZ', 0] : ['RZD', 1], latent_image: ['RE', 0] } }
      : { class_type: 'KSampler', inputs: { ...graph['5'].inputs, model, latent_image: ['RE', 0], denoise: r.denoise } };
    if (r.sigmas) graph.RZ = { class_type: 'ManualSigmas', inputs: { sigmas: r.sigmas.join(', ') } };
    else if (recipe?.sigmaNode) {
      // The tail KSampler's own denoise would take, on a schedule made for the refined size.
      const total = Math.floor(intent.steps / r.denoise);
      if (total > 10000) throw new RecipeCompileError('INVALID_INPUT', 'refine', 'Derived refine steps exceed 10000.', 'Increase its denoise or reduce steps.');
      graph.RZ = { class_type: recipe.sigmaNode, inputs: { steps: total, width: r.width, height: r.height } };
      graph.RZD = { class_type: 'SplitSigmas', inputs: { sigmas: ['RZ', 0], step: total - intent.steps } };
    }
    graph.R6 = { class_type: tiled ? 'VAEDecodeTiled' : 'VAEDecode', inputs: { samples: ['R5', 0], vae, ...tiles } };
    graph.PG = { class_type: 'DEAS_ImagePostprocessGate', inputs: { baseline: ['B7', 0], image: ['R6', 0] } };
    graph['7'] = { ...graph['7'], inputs: { ...graph['7'].inputs, images: ['PG', 0] } };
  }
  // Civitai links resources only by hash from an A1111 `parameters` chunk, which core SaveImage cannot write; the DaSiWa saver (Output package) adds it beside prompt/workflow.
  if (['DaSiWa_MetadataImageSaver', 'DaSiWa_MetadataConfig'].every(node => allowlist.nodes.includes(node))) {
    const graph = result.graph as Record<string, ApiNode>;
    graph.M = { class_type: 'DaSiWa_MetadataConfig', inputs: { save_workflow: true, model_hash: '', node_positive: ['2', 0], node_negative: ['3', 0], node_model: ['1', 0], node_latent: ['5', 0] } };
    for (const id of graph.B7 ? ['7', 'B7'] : ['7']) {
      graph[id] = { class_type: 'DaSiWa_MetadataImageSaver', inputs: { images: graph[id].inputs.images, filename_prefix: graph[id].inputs.filename_prefix, file_format: intent.imageFormat ?? 'png', compression: intent.imageCompression ?? 44, save_output: true, metadata_config: ['M', 0] } };
    }
  }
  if (intent.previewOnly) {
    // Final savers write to ComfyUI's temp folder. The DaSiWa saver keeps its metadata and post-save output with save_output off;
    // plain SaveImage becomes PreviewImage, which has no output for the refine gate.
    const graph = result.graph as Record<string, ApiNode>;
    for (const id of graph.B7 ? ['7', 'B7'] : ['7']) {
      if (graph[id].class_type === 'DaSiWa_MetadataImageSaver') graph[id] = { ...graph[id], inputs: { ...graph[id].inputs, save_output: false } };
      else if (graph.B7) throw new RecipeCompileError('MISSING_CAPABILITY', 'previewOnly', 'Preview only with Refine or Multi-pass needs the DaSiWa image saver (Output package).', 'Update the backend node packs or turn Preview only off.');
      else graph[id] = { class_type: 'PreviewImage', inputs: { images: graph[id].inputs.images } };
    }
  }
  if (intent.wildcard) {
    const graph=result.graph as Record<string,ApiNode>;
    graph.WP={class_type:wildcardNode,inputs:{...intent.wildcard,selection_state:JSON.stringify(intent.wildcard.selection_state),positive_input:intent.positivePrompt,negative_input:intent.negativePrompt}};
    graph['2']={...graph['2'],inputs:{...graph['2'].inputs,text:['WP',0]}};
    if (graph['3'].class_type === 'CLIPTextEncode') graph['3']={...graph['3'],inputs:{...graph['3'].inputs,text:['WP',1]}};
    if (graph.M) graph.M={...graph.M,inputs:{...graph.M.inputs,text_positive:['WP',0],text_negative:['WP',1]}};
  }
  // MD-10 slice B: the H3-Image family's cond node takes the pictures itself - image_1 is the
  // picture to edit, the rest are <Picture n> references under the node's own labelling; the
  // shape matches jobs.rs's cond-node arm exactly. The video H3 arm keeps the skip below.
  if (intent.nativeImageReference?.method === 'minimax-h3' && recipe?.condNode) {
   const graph = result.graph as Record<string, ApiNode>;
   intent.nativeImageReference.images.forEach((image, n) => {
    graph[`RI${n}`] = { class_type: 'LoadImage', inputs: { image } };
    graph['2'] = { ...graph['2'], inputs: { ...graph['2'].inputs, [`image_${n + 1}`]: [`RI${n}`, 0] } };
   });
  }
  // MiniMax H3 references are part of the native H3 edit graph (jobs.rs::h3_edit), not a prompt-encoder swap.
  if (intent.nativeImageReference && intent.nativeImageReference.method !== 'minimax-h3') {
    const graph = result.graph as Record<string, ApiNode>;
    const qwen = intent.nativeImageReference.method === 'qwen-image-2.1';
    // MD-12: the resolution knob rides the intent when set (the node's native law owns geometry
    // then); unset keeps the zero law - the QR scale pins the first reference to the canvas.
    const qwenRes = qwen ? intent.nativeImageReference.resolution ?? 0 : 0;
    const inputs: Record<string, string | number | boolean | ApiLink> = {
      clip, prompt: graph['2'].inputs.text, negative_prompt: graph['3'].inputs.text,
      ...(qwen ? { vae, resolution: qwenRes } : {}),
    };
    intent.nativeImageReference.images.forEach((image, n) => {
      graph[`RI${n}`] = { class_type: 'LoadImage', inputs: { image } };
      inputs[`${qwen ? 'images.' : ''}image_${n + 1}`] = [qwen && n === 0 && qwenRes === 0 ? 'QR' : `RI${n}`, 0];
    });
    // The first Qwen reference fixes output geometry; remaining references use the node's native /32 rounding.
    if (qwen && qwenRes === 0) graph.QR = { class_type: 'ImageScale', inputs: { image: ['RI0', 0], upscale_method: 'lanczos', width: canvas.width, height: canvas.height, crop: 'center' } };
    graph.QI = { class_type: nativeImageReferenceEncoders[intent.nativeImageReference.method], inputs };
    if (graph.M) graph.M = { ...graph.M, inputs: { ...graph.M.inputs, text_positive: inputs.prompt, text_negative: inputs.negative_prompt } };
    delete graph['2']; delete graph['3']; if (qwen) delete graph['4'];
    for (const [id, node] of Object.entries(graph)) {
      const rewired = { ...node.inputs };
      for (const [key, value] of Object.entries(rewired)) {
        if (Array.isArray(value) && value[1] === 0) {
          if (value[0] === '2') rewired[key] = ['QI', 0];
          if (value[0] === '3') rewired[key] = ['QI', 1];
          if (qwen && value[0] === '4') rewired[key] = ['QI', 2];
        }
      }
      graph[id] = { ...node, inputs: rewired };
    }
  }
  if(intent.lyingSigma?.factor){
    const issue=lyingSigmaScheduleIssue(intent.sampler,intent.steps,intent.denoise??1,result.graph['5'].class_type!=='KSampler');
    if(issue)throw new RecipeCompileError('INVALID_INPUT','lyingSigma',issue==='sampler'?'Lying Sigma requires an explicit sigma schedule for this sampler.':'Lying Sigma derived scheduler steps exceed 10000.','Set Lying Sigma to 0 or use a supported schedule.');
  }
  applyLyingSigma(result.graph as Record<string,ApiNode>,intent.lyingSigma);
  const emitted = Object.freeze([...new Set(Object.values(result.graph).map(node => node.class_type))]);
  for (const node of emitted) {
    if (checkModel(undefined,{loaders:allowlist.nodes,requiredLoaders:[node]}).availability==='missing') throw new RecipeCompileError('MISSING_CAPABILITY', node, node === 'DEAS_ImagePostprocessGate' ? 'Refine and Multi-pass require the DEAS lazy gate and a compatible post-save saver output; update the owned backend or disable post-processing.' : 'Required built-in node is unavailable.', 'Verify a compatible backend with this built-in node before compiling.');
  }
  if (checkModel(undefined,{name:intent.checkpoint,available:d?(isGguf(intent.checkpoint)?allowlist.ggufDiffusionModels:allowlist.diffusionModels)??[]:allowlist.checkpoints}).availability==='missing') throw new RecipeCompileError('MISSING_MODEL', 'checkpoint', 'Checkpoint is not in the verified model list.', 'Select an exact checkpoint identifier from the verified backend model list.');
  if (d && !((isGguf(d.textEncoder) ? allowlist.ggufTextEncoders : allowlist.textEncoders)?.includes(d.textEncoder) && allowlist.vaes?.includes(d.vae) && (d.textEncoder2 !== undefined /* the dual loader has its own type list, checked below */ || (isGguf(d.textEncoder) ? allowlist.ggufClipTypes : allowlist.clipTypes)?.includes(d.clipType)))) throw new RecipeCompileError('MISSING_MODEL', 'diffusion', 'Text encoder, VAE or CLIP type is not in the verified backend lists.', 'Select files and a CLIP type the backend lists.');
  if (d?.textEncoder2) {
    const gguf = isGguf(d.textEncoder) || isGguf(d.textEncoder2);
    const encoders = gguf ? allowlist.ggufDualTextEncoders : allowlist.dualTextEncoders;
    const types = gguf ? allowlist.ggufDualClipTypes : allowlist.dualClipTypes;
    if (!encoders?.includes(d.textEncoder) || !encoders.includes(d.textEncoder2) || !types?.includes(d.clipType)) throw new RecipeCompileError('MISSING_MODEL', 'diffusion.textEncoder2', 'Dual text encoders or CLIP type are not in the verified backend lists.', 'Select both encoder files and a CLIP type the backend lists for the dual loader.');
  }
  // object_info lists only the input folder; ComfyUI resolves an `[output]` file itself (containment + existence in LoadImage).
  for (const image of [intent.inputImage, ...(intent.imageReference?.images.map(e => e.image) ?? []), ...(intent.nativeImageReference?.images ?? []), ...(intent.inputLayers ?? []).map(l => l.image)]) if (image !== undefined && !image.endsWith(' [output]') && !isUploadedMask(image) && !allowlist.images?.includes(image)) throw new RecipeCompileError('MISSING_MODEL', 'inputImage', 'Input image is not in the backend input folder list.', 'Pick a file the backend lists in its input folder.');
  if (intent.imageReference && !allowlist.visionModels?.includes(intent.imageReference.visionModel)) throw new RecipeCompileError('MISSING_MODEL', 'visionModel', 'CLIP-vision model is not in the verified vision model list.', 'Install the model in the backend vision folder and reload prerequisites.');
  for (const name of [intent.upscaleModel, intent.refine?.upscaleModel]) if (name !== undefined && !allowlist.upscaleModels?.includes(name)) throw new RecipeCompileError('MISSING_MODEL', 'upscaleModel', 'Upscale model is not in the verified model list.', 'Pick an upscale model the backend lists.');
  for (const lora of loras) {
    if (!allowlist.loras?.includes(lora.name)) throw new RecipeCompileError('MISSING_MODEL', 'loras', 'LoRA is not in the verified model list.', 'Select exact LoRA identifiers from the verified backend model list.');
  }
  for (const row of dials) {
    if (!allowlist.loras?.includes(row.dial)) throw new RecipeCompileError('MISSING_MODEL', 'dials', 'Dial file is not in the verified LoRA list.', 'Put the dial file into the backend models/loras/dials/ folder or switch the row off.');
  }
  for (const [field, available] of [['sampler', allowlist.samplers], ['scheduler', allowlist.schedulers]] as const) {
    if (!available.includes(intent[field])) throw new RecipeCompileError('MISSING_CAPABILITY', field, 'Choice is not verified on this backend.', 'Select a choice available in the verified backend capability list.');
  }
  const family=families.find(f=>f.id===(d?.family??intent.family));
  const selected:[string|undefined,readonly string[],ComponentSlot?][]=[
    [intent.checkpoint,d?['diffusion_models','unet']:['checkpoints']],
    [d?.textEncoder,['text_encoders','clip'],'textEncoders'],[d?.textEncoder2,['text_encoders','clip'],'textEncoders'],[d?.vae,['vae'],'vaes'],
    [intent.imageReference?.visionModel,['clip_vision']],
    ...[intent.upscaleModel,intent.refine?.upscaleModel].map(name=>[name,['upscale_models']] as [string|undefined,string[]]),
    ...loras.map(l=>[l.name,['loras']] as [string,string[]])
  ];
  for(const [name,categories,slot] of selected){
    if(!name)continue;
    const local=models.find(m=>m.name===name&&categories.includes(m.category));
    const expected=slot&&!intent.componentOverrides?.[slot]?(family as {components?:Partial<Record<ComponentSlot,string[]>>}|undefined)?.components?.[slot]:undefined;
    const check=checkModel(local,{name,component:expected});
    if(check.compatibility==='blocked')throw new RecipeCompileError('INVALID_INPUT',slot??'model',check.reasons.map(r=>r.code).join(', '),'Repair model metadata or select an intact compatible file.');
  }
  // Match the native image savers for local recipe previews.
  if (intent.nameStages) {
    const r = intent.refine;
    const model = r?.upscaleModel || intent.upscaleModel;
    const resize = r ? r.width > intent.width || r.height > intent.height : !!intent.inputResize;
    const label = model ? (intent.nameStages.includes('model') && 'Model_Upscale')
      : resize && intent.nameStages.includes('resize') && 'Lanczos_Upscale';
    if (label) {
      const prefix = intent.outputPrefix + '_UPSCALE_' + label;
      if (!safeOutputPrefix(prefix)) throw new RecipeCompileError('INVALID_INPUT', 'outputPrefix', 'Output name is too long with upscale labels.', 'Shorten the output name.');
      const graph = result.graph as Record<string, ApiNode>;
      graph['7'] = { ...graph['7'], inputs: { ...graph['7'].inputs, filename_prefix: prefix } };
      if (graph.B7) graph.B7 = { ...graph.B7, inputs: { ...graph.B7.inputs, filename_prefix: intent.outputPrefix + '_NATIVE' } };
    }
  }
  (result as { requiredNodes: readonly string[] }).requiredNodes = emitted;
  for (const node of Object.values(result.graph)) {
    for (const value of Object.values(node.inputs)) if (Array.isArray(value)) Object.freeze(value);
    Object.freeze(node.inputs);
    Object.freeze(node);
  }
  Object.freeze(result.graph);
  for (const model of result.requiredModels) Object.freeze(model);
  Object.freeze(result.requiredModels);
  return Object.freeze(result);
}
