import type { H3FaceRefineBlock } from './sam3';
import type { MultiPassBlock } from './multiPass';
import type { VideoPreviewConfig } from './videoPreview';
import type { AudioEnhanceIntent } from './audioEnhance';
import type { RunOptions } from './execution';
/** Video recipe intent (native compiler `jobs_video.rs`), one per model family; the TS side only types it and derives frame counts. */
export type VideoFamily='ltx-2'|'wan'|'minimax-h3'|'minimax-h3-hyperflow';
/** The HyperFlow Flash GGUF variant shares the MiniMax H3 Director block and pipeline semantics. */
export const isH3Video=(f?:VideoFamily):f is 'minimax-h3'|'minimax-h3-hyperflow'=>f==='minimax-h3'||f==='minimax-h3-hyperflow';
export const videoCodecs=['Auto','AV1','VP9','H.265 (HEVC)','H.264'] as const;
export const videoContainers=['Auto','WebM','MKV','MP4','Animated WebP','Animated AVIF'] as const;
export const bitDepths=['Auto','8-bit','10-bit'] as const;
export const audioCodecs=['Auto','AAC','Opus','MP3'] as const;
export const audioBitrates=['64k','96k','128k','160k','192k','256k','320k'] as const;
/** DaSiWa Enhanced Video Combine settings plus the image saver's format; chosen in the Options tab. */
export interface VideoOutput { codec:typeof videoCodecs[number]; container:typeof videoContainers[number]; bitDepth:typeof bitDepths[number]; quality:number; audioCodec:typeof audioCodecs[number]; audioBitrate:typeof audioBitrates[number]; saveFirstFrame:boolean; saveLastFrame:boolean; imageFormat:'png'|'webp'; imageCompression:number }
export const defaultVideoOutput:VideoOutput={codec:'Auto',container:'Auto',bitDepth:'Auto',quality:20,audioCodec:'Auto',audioBitrate:'192k',saveFirstFrame:false,saveLastFrame:false,imageFormat:'png',imageCompression:44};
const inList=(list:readonly string[],v:unknown)=>typeof v==='string'&&list.includes(v);
export const isVideoOutput=(v:unknown):v is VideoOutput=>{
 const o=v as VideoOutput;
 return !!o&&typeof o==='object'&&inList(videoCodecs,o.codec)&&inList(videoContainers,o.container)&&inList(bitDepths,o.bitDepth)&&Number.isInteger(o.quality)&&o.quality>=0&&o.quality<=51
  &&inList(audioCodecs,o.audioCodec)&&inList(audioBitrates,o.audioBitrate)&&typeof o.saveFirstFrame==='boolean'&&typeof o.saveLastFrame==='boolean'&&inList(['png','webp'],o.imageFormat)&&Number.isInteger(o.imageCompression)&&o.imageCompression>=0&&o.imageCompression<=100;
};
/** A DaSiWa Director REF2VA timeline item; `file` is an uploaded input name. */
export interface H3Media { type:'image'|'video'|'audio'; file:string; slot:number; mediaMode?:'video'|'audio'|'video_audio'; trimStart?:number; trimEnd?:number; /** The clip's own soundtrack: anchored at its first frame, not only a reference. */ soundtrack?:true }
/** DaSiWa Director input scaling of references (`timeline_data.resolution.input_scaling`); absent = `Fill and crop`. */
export const h3Scalings=['Off','Auto','Target','Fit','Fill and crop','Fit and pad','Long side with divisible crop'] as const;
export type H3Scaling=typeof h3Scalings[number];
export const h3OverlapFrames=[73,56,39,22,5] as const;
export type H3OverlapFrames=typeof h3OverlapFrames[number];
export const isH3OverlapFrames=(v:unknown):v is H3OverlapFrames=>h3OverlapFrames.some(n=>n===v);
/** LTX 2.x pins the source checkpoint's tail: 8k+1 pixel frames (k+1 latent frames); the native validator takes 9–241. */
export const ltxOverlapFrames=[9,17,25,33,41,49,57,65,73] as const;
export type LtxOverlapFrames=typeof ltxOverlapFrames[number];
export const isLtxOverlapFrames=(v:unknown):v is LtxOverlapFrames=>ltxOverlapFrames.some(n=>n===v);
/** `sourceId` '' = a new take; a continuation sends its overlap, and its `frames` are overlap + the new frames. */
export interface LtxTimelineBlock { globalPrompt?:string; epsilon?:number; segments:{seconds:number;prompt:string}[] }
export interface LtxContinuity { session:string; sourceId:string; capture:boolean; overlapFrames?:LtxOverlapFrames; /** `segment` = decode/export only what a continuation adds (the checkpoint stays cumulative). */ outputMode?:'full'|'segment' }
export interface H3Continuity { sourceKind?:'video'; session:string; sourceId:string; capture:boolean; action:string; outputMode:'full'|'segment'; overlapFrames?:H3OverlapFrames; useReferences?:boolean; /** Holds the chain's first picture (node pack 0.5.97), or that of the clip `anchorId` names; native keeps the measured settings. */ degradationProtection?:{enabled:true;anchorId?:string}; durationSeconds?:number; /** The pinned checkpoint clip's cumulative frame count as Studio read it (17k + 5). Sent only with a dial time curve; native reads the session list again and refuses a difference. */ sourceFrames?:number }
/** TVE post-processing on the decoded frames (native `jobs_video_post.rs`): model upscale → RTX refine → frame generation. */
export const rtxQualities=['Low','Medium','High','Ultra'] as const;
export const rtxUpscaleModes=['VSR','High Bitrate','Streaming Medium','Streaming Ultra'] as const;
export const frameGenModes=['LOW','MEDIUM','HIGH'] as const;
export type RtxQuality=typeof rtxQualities[number];
export const loopAudios=['crossfade','beat'] as const;
export const deropePresets=['balanced','max quality','economy'] as const;
export type DeropePreset=typeof deropePresets[number];
export const deropeInjects=[0.48,0.7] as const;
export type LoopAudio=typeof loopAudios[number];
export interface VideoPost {
 /** DaSiWa Seamless Loop, first in the chain: trims the frames to a loop at unchanged fps and loops the audio. */
 loop?:{ backend:'rife'; model:string; audio:LoopAudio }|{ backend:'rtx'; audio:LoopAudio };
 upscaleModel?:string;
 /** RelayVSR (core ComfyUI): one-step Wan keyframes + Flash decoder, exactly ×2/×4 by the files' header scale; replaces upscaleModel and RTX upscale. `detail` absent = 1. `memorySaver` absent = ON: the graph runs the keyframe model through `DaSiWa_RelayVSRMemorySaver` (node pack 0.5.73+; preflight drops the node on older packs). */
 relayVsr?:{ scale:2|4; model:string; vae:string; detail?:number; memorySaver?:boolean };
 /** RTX disk fallback (`use_mmap`) for both RTX nodes; only for batches that exceed available RAM. Legacy switch, compiled like `diskOutput: auto`. */
 useMmap?:boolean;
 /** RTX output disk tier (`disk_output`, node pack 0.5.71; native sends `use_mmap` to older packs): off = refuse with the real numbers, auto = disk-backed only when RAM cannot hold the batch. `always` (0.3.91 intents) is accepted and means the same: the node resolves it like auto. */
 diskOutput?:typeof diskOutputModes[number];
 rtx?:{ denoise?:RtxQuality; deblur?:RtxQuality; upscale?:{ mode:typeof rtxUpscaleModes[number]; quality:RtxQuality; scale:number }; chunkFrames?:number };
 frameGeneration?:{ engine:'rtx'; multiplier:number; mode:typeof frameGenModes[number] }|{ engine:'rife'; multiplier:number; model:string };
 /** MiniMax H3 de-rope second pass (generation only, never TVE); `lora` = turbo pass, absent = base model. */
 derope?:DeropeBlock;
}
export interface DeropeBlock { preset:DeropePreset; inject:typeof deropeInjects[number]; lora?:string; keepBackground?:boolean; distilled?:true }
/** Whether the Stream control can run this chain window by window from the decoded frames (PLAN P-02d):
 * model upscale or RelayVSR with optional RIFE. One mirror of `jobs_video_post.rs::post_streamable`
 * (RTX refine/frame generation, Seamless loop and De-rope need the whole clip). */
export function postStreamable(p:VideoPost):boolean{
 return !p.rtx&&!p.loop&&!p.derope&&(!p.frameGeneration||p.frameGeneration.engine==='rife');
}
/** `DaSiWa_RTX_UpscalerRefiner.disk_output` (issue #86). */
export const diskOutputModes=['off','auto','always'] as const;
export type DiskOutputMode=typeof diskOutputModes[number];
/** The engine's RTX leg law as ONE mirror (`src-tauri/src/jobs_video_post.rs::rtx_post_leg_refusal`,
 * applied at both the compiler and the door): the RTX stage cannot yet measure these legs' output
 * canvas, so a row carrying any of them beside `rtxPost` is refused by name. A row refuses when it
 * carries `refine`, `inputResize` or `inpaintCrop`, or a `latentUpscale` that reshapes the latent
 * (`scale` != 1 — absent reads as 1 — or the `regenerate` block). The image intent builder checks the
 * composed row with it, and the run row re-checks after the inpaint crop leg rides (W1). */
export function rtxPostRefusedLeg(row:{refine?:unknown;inputResize?:unknown;inpaintCrop?:unknown;latentUpscale?:{scale?:number;regenerate?:unknown}}|undefined|null):boolean{
 if(!row)return false;
 if(row.refine!==undefined||row.inputResize!==undefined||row.inpaintCrop!==undefined)return true;
 const u=row.latentUpscale;
 if(u!==undefined){const scale=u.scale??1;return scale!==1||u.regenerate!==undefined;}
 return false;
}
const multiplierOk=(m:unknown)=>Number.isInteger(m)&&(m as number)>=2&&(m as number)<=16;
const chunkFramesOk=(n:unknown)=>Number.isInteger(n)&&(n as number)>=1&&(n as number)<=1024;
export const isVideoPost=(v:unknown):v is VideoPost=>{
 const p=v as VideoPost;
 if(!p||typeof p!=='object'||!Object.keys(p).length||Object.keys(p).some(k=>!['upscaleModel','relayVsr','rtx','frameGeneration','useMmap','diskOutput','loop','derope'].includes(k)))return false;
 const rv=p.relayVsr;
 if(rv!==undefined&&!(rv&&typeof rv==='object'&&Object.keys(rv).every(k=>['scale','model','vae','detail','memorySaver'].includes(k))&&(rv.scale===2||rv.scale===4)&&typeof rv.model==='string'&&typeof rv.vae==='string'&&(rv.detail===undefined||(Number.isFinite(rv.detail)&&rv.detail>=0&&rv.detail<=1))&&(rv.memorySaver===undefined||typeof rv.memorySaver==='boolean')))return false;
 const d=p.derope;
 if(d!==undefined&&!(d&&inList(deropePresets,d.preset)&&deropeInjects.some(v=>v===d.inject)&&(d.lora===undefined||typeof d.lora==='string')&&(d.keepBackground===undefined||typeof d.keepBackground==='boolean')&&(d.distilled===undefined||(d.distilled===true&&d.lora===undefined))))return false;
 const l=p.loop;
 if(l!==undefined&&!(l&&inList(loopAudios,l.audio)&&(l.backend==='rtx'||(l.backend==='rife'&&typeof l.model==='string'))))return false;
 if(p.upscaleModel!==undefined&&typeof p.upscaleModel!=='string')return false;
 if(p.useMmap!==undefined&&typeof p.useMmap!=='boolean')return false;
 if(p.diskOutput!==undefined&&!inList(diskOutputModes,p.diskOutput))return false;
 const r=p.rtx;
 if(r!==undefined&&(!r||typeof r!=='object'||!Object.keys(r).length||(r.denoise!==undefined&&!inList(rtxQualities,r.denoise))||(r.deblur!==undefined&&!inList(rtxQualities,r.deblur))
  ||(r.chunkFrames!==undefined&&!chunkFramesOk(r.chunkFrames))
  ||(r.upscale!==undefined&&!(inList(rtxUpscaleModes,r.upscale.mode)&&inList(rtxQualities,r.upscale.quality)&&Number.isFinite(r.upscale.scale)&&r.upscale.scale>=1&&r.upscale.scale<=4))))return false;
 const f=p.frameGeneration;
 return f===undefined||(f.engine==='rtx'&&multiplierOk(f.multiplier)&&inList(frameGenModes,f.mode))||(f.engine==='rife'&&multiplierOk(f.multiplier)&&typeof f.model==='string');
};
/** Output frame rate of a post chain; frame generation multiplies the source cadence. */
export const videoPostFrameRate=(fps:number,post:VideoPost|undefined)=>fps*(post?.frameGeneration?.multiplier??1);
type Size2={readonly width:number;readonly height:number};
interface VideoBase { readonly nameStages?: readonly import('./outputNaming').NamingStage[]; /** The saved size when it is not on the model's grid; `width`/`height` is the rendered canvas. */ readonly exactSize?:Size2; readonly multiPass?:MultiPassBlock; readonly streamDecode?:true; readonly faceRefine?:H3FaceRefineBlock; readonly enhancedPreview?:VideoPreviewConfig; readonly audioEnhance?:AudioEnhanceIntent; readonly recipeId:'video-generation'; readonly version:1; readonly positivePrompt:string; readonly negativePrompt:string; readonly model:string; readonly textEncoder:string; readonly vae:string; readonly seed:number; readonly width:number; readonly height:number; readonly frames:number; readonly frameRate:number; readonly steps:number; readonly cfg:number; readonly sampler:string; readonly scheduler:string; readonly outputPrefix:string; readonly output:Omit<VideoOutput,'imageFormat'|'imageCompression'>; readonly firstFrame?:string; readonly lastFrame?:string; readonly sourceVideo?:string; readonly loras?:readonly {name:string;strength:number;target?:'high'|'low'}[]; readonly options?:RunOptions; readonly chunks?:number; readonly videoPost?:VideoPost }
/** Optional `DaSiWaH3TiledUpscale` inputs; omitted keys keep the node defaults in `h3LatentDefaults`. */
export interface H3LatentAdvanced { cfg?:number; scheduler?:string; precision?:'auto'|'bf16'|'fp16'|'fp32'; memoryBudgetMb?:number; spatialTiling?:boolean; temporalChunking?:boolean; spikeGuard?:boolean; guardSensitivity?:number; guardStrength?:number; guardMode?:'burn_direction'|'both'; memoryPlanning?:boolean; memoryReservePct?:number; continuitySoftRefine?:boolean; continuityMaskStrength?:number; sharpness?:number; temporalJoin?:'prefix'|'crossfade'; tileReferences?:'full'|'crop_video'|'crop_all'; weightResidency?:'auto'|'keep'|'stream'; maxResidentGb?:number }
export const h3LatentDefaults:Required<H3LatentAdvanced>={cfg:1,scheduler:'simple',precision:'auto',memoryBudgetMb:0,spatialTiling:true,temporalChunking:true,spikeGuard:false,guardSensitivity:4.3,guardStrength:1,guardMode:'burn_direction',memoryPlanning:true,memoryReservePct:5,continuitySoftRefine:false,continuityMaskStrength:1,sharpness:1,temporalJoin:'prefix',tileReferences:'full',weightResidency:'auto',maxResidentGb:0};
/** Only values that differ from the node defaults, so untouched options leave intents and graphs unchanged. */
export const h3LatentChanged=(a:H3LatentAdvanced|undefined):H3LatentAdvanced|undefined=>{
 const changed=Object.fromEntries(Object.entries(a??{}).filter(([k,v])=>k in h3LatentDefaults&&v!==h3LatentDefaults[k as keyof H3LatentAdvanced]));
 return Object.keys(changed).length?changed as H3LatentAdvanced:undefined;
};
export interface H3LatentUpscale { model:string; scale:number; steps:number; denoise:number; advanced?:H3LatentAdvanced; regenerate?:never }
export type H3RegenerateTarget='1080P'|'2K'|'4K'|'Original';
export const h3RegenerateTargets:readonly H3RegenerateTarget[]=['1080P','2K','4K','Original'];
/** Hi-Res preset with independent LoRA strength and optional shared refinement/2D-tier controls; absent tuning retains the full preset. */
export interface H3RegenerateUpscale { model:string; regenerate:{lora:string;target:H3RegenerateTarget;strength?:number;denoise?:number;/** Node pack 0.5.68 `refine_start`: two steps from this noise level, 0 < start < 0.909375; replaces `denoise`. */start?:number;sharpness?:number;spatialTiling?:boolean;/** false = one temporal window (default on: windows of up to 30 latent tokens, each running every refine step) */temporalChunking?:false;model?:string}; scale?:never; steps?:never; denoise?:never; advanced?:never }
export interface LtxLatentUpscale { model:string; scale:2; regenerate?:never }
/** Matches Python round, not JavaScript's half-up rounding. */
const roundHalfEven=(x:number)=>{const lo=Math.floor(x);return x-lo===0.5?(lo%2===0?lo:lo+1):Math.round(x);};
export function latentUpscaleSize(family:VideoFamily,size:{width:number;height:number},scale:number){
 const edge=(n:number)=>family==='ltx-2'?n*2:Math.max(32,roundHalfEven(n*scale/32)*32);
 return {width:edge(size.width),height:edge(size.height)};
}
const regenerateGrids:Record<Exclude<H3RegenerateTarget,'Original'>,[number,number]>={'1080P':[1920,1088],'2K':[2560,1440],'4K':[3840,2176]};
/** Mirror of native `regenerate_size`: the target grid within 5 % of its aspect (orientation kept), else the draft aspect at the target's short side. */
export function regenerateSize(width:number,height:number,target:H3RegenerateTarget){
 if(target==='Original')return {width,height};
 const [long,short]=regenerateGrids[target],min=Math.max(1,Math.min(width,height));
 if(Math.abs(Math.max(width,height)/min/(long/short)-1)<=0.05)return height>width?{width:short,height:long}:{width:long,height:short};
 const edge=(n:number)=>roundHalfEven(n*short/min/32)*32;
 return {width:edge(width),height:edge(height)};
}
/** Mirror of native SplitSigmasDenoise on the 3-step Hi-Res preset: refine steps that actually run (0 = upscale only, no regeneration). */
export const regenerateSteps=(denoise:number)=>roundHalfEven(3*denoise);
/** First sigma of the published Hi-Res schedule: a start at or above it runs the full published 3-step recipe. */
export const REGENERATE_FULL_START=0.909375;
/** Default Hi-Res start noise: 0.1 under the measured sweet spot 0.70 (two steps on the reference shape, A/B 2026-12-05). */
export const REGENERATE_DEFAULT_START=0.6;
/** Refine steps of a Regenerate block: two from `start`, otherwise the published schedule's tail. */
export const regenerateBlockSteps=(r:{start?:number;denoise?:number})=>r.start!==undefined?2:regenerateSteps(r.denoise??1);
/** The start-noise view of a legacy `denoise`: the first sigma of the published tail it selects (0 = upscale only). */
export const regenerateStartOf=(r:{start?:number;denoise?:number})=>r.start??[0,0.6666666666666666,0.8571428571428571,REGENERATE_FULL_START][regenerateSteps(r.denoise??1)];
/** Final canvas of a latent upscale block of either kind. */
export const latentOutputSize=(family:VideoFamily,size:{width:number;height:number},u:H3LatentUpscale|H3RegenerateUpscale|LtxLatentUpscale)=>
 u.regenerate?regenerateSize(size.width,size.height,u.regenerate.target):latentUpscaleSize(family,size,u.scale??1);
/** Experimental Dial Rack rows (native `validate_dials`; MiniMax H3 families only, see docs/DIALS.md): a dial file inside `dials/` and its strength; `time` varies it over whole-piece seconds; its `audio` is the node's mode for the soundtrack (`follow`, the default when absent, or `protect`: the row leaves the audio undialled). */
/** `steps` = sampler steps the curve blends on (each costs one extra model call); absent = the compiler's default for the job's step count. */
export interface H3DialCurve { type:'keys'; points:readonly (readonly [seconds:number,level:number])[]; unit:'seconds'; interp?:'linear'|'step'; smooth?:number; steps?:number; audio?:'follow'|'protect' }
export interface H3DialRow { dial:string; strength:number; on?:boolean; time?:H3DialCurve }
/** What both MiniMax H3 video families share (the HyperFlow Flash GGUF variant uses the same Director block). */
interface H3VideoFields { readonly latentUpscale?:H3LatentUpscale|H3RegenerateUpscale; readonly h3:{transition?:H3Transition;mode:'T2VA'|'I2VA'|'L2VA'|'FL2VA'|'REF2VA';audioVae:string;shiftVideo:number;shiftAudio:number;references:{slot:0|1;image:string}[];media?:H3Media[];continuity?:H3Continuity;inputScaling?:H3Scaling;refmods?:{slot:number;name:string;strength:number;description?:string}[];/** Saves the sound alone (FLAC); the picture is sampled on the run's canvas and never decoded. */audioOnly?:true} }
export type VideoIntentV1=VideoBase&(
 |{readonly family:'ltx-2';readonly latentUpscale?:LtxLatentUpscale;readonly ltx:{/** LTX 2.3 only: LTX 2.5 loads one Gemma 4 file with the projection baked in. */textProjection?:string;audioVae:string;passes:1|2|3;spatialUpscaler?:string;keyframes?:{image:string;frame:number;strength:number}[];sourceStrength?:number;/** The source clip's own sound: frozen while sampling, kept as it is in the file. */keepSourceAudio?:true;continuity?:LtxContinuity;timeline?:LtxTimelineBlock}}
 |{readonly family:'wan';readonly latentUpscale?:never;readonly wan:{lowModel:string;shiftHigh:number;shiftLow:number;refinerStep:number}}
 // Dials are on the MiniMax H3 families only (HyperFlow Flash included): native `validate_dials` refuses them for every other family.
 |(H3VideoFields&{readonly family:'minimax-h3'|'minimax-h3-hyperflow';readonly dials?:readonly H3DialRow[]}));
/** Options → Audio only: the square canvas H3 samples its unused picture on, or the run's own canvas. */
export const audioOnlySizes=['256','384','512','canvas'] as const;
export type AudioOnly=''|typeof audioOnlySizes[number];
export const isAudioOnly=(v:unknown):v is AudioOnly=>v===''||audioOnlySizes.some(s=>s===v);
export const audioOnlyCanvas=(v:AudioOnly,canvas:Size2):Size2=>v&&v!=='canvas'?{width:Number(v),height:Number(v)}:canvas;
/** The Options choice a saved audio-only run came from. */
export const audioOnlyOf=(size:Size2):AudioOnly=>size.width===size.height?audioOnlySizes.find(s=>s===String(size.width))??'canvas':'canvas';
export const isVideoIntent=(i:{recipeId:string}):i is VideoIntentV1=>i.recipeId==='video-generation';
/** Director parity Join clips: model-free DaSiWaH3ClipAssemble prompt (native `jobs_video::join`); trims are seconds. */
export interface H3Transition { files:readonly {filename:string;trimStart?:number|null;trimEnd?:number|null}[];contextFrames:number;transitionFrames:number;prompt?:string }
export type H3JoinIntentV1={readonly recipeId:'h3-join';readonly version:1;readonly h3:{readonly join:
 |{readonly kind:'segments';readonly session:string;readonly chain:readonly string[];readonly copyVideo?:boolean;readonly smoothAudioSeams?:boolean;readonly filenamePrefix?:string}
 |{readonly kind:'files';readonly files:readonly {readonly filename:string;readonly trimStart?:number|null;readonly trimEnd?:number|null}[];readonly copyVideo?:boolean;readonly smoothAudioSeams?:boolean;readonly filenamePrefix?:string}}};
/** TVE tab: enhance an uploaded source video with the same chain (native `compile_enhance`); the source stays the baseline. */
export interface VideoEnhanceIntentV1 { readonly nameStages?: readonly import('./outputNaming').NamingStage[]; readonly audioEnhance?:AudioEnhanceIntent; readonly recipeId:'video-enhance'; readonly version:1; readonly sourceVideo:string; readonly frameRate:number; readonly seed:number; readonly videoPost:VideoPost; readonly output?:Omit<VideoOutput,'imageFormat'|'imageCompression'>; readonly outputPrefix?:string; /** PLAN P-09d: enhance only this part of the source (Core `Video Slice`), in seconds. */ sourceRange?: { start: number; duration: number };}
export const isVideoEnhanceIntent=(i:{recipeId:string}):i is VideoEnhanceIntentV1=>i.recipeId==='video-enhance';
/** Frame counts as the owner's workflows compute them: LTX/Wan `round(s·fps/8)·8+1`, MiniMax H3 `17k+5` at 24 fps (snapped up). */
export function videoFrames(family:VideoFamily,seconds:number,fps:number):number{
 if(isH3Video(family)){const n=Math.max(5,Math.round(seconds*24));return n+(((5-(n%17))%17)+17)%17;}
 return Math.max(family==='wan'?5:9,Math.round(seconds*fps/8)*8+1);
}
/** Feed-forward chunk count from the OmniForge/FastFidelity formula; `headroom` 1 ≈ 24 GB … 4 ≈ 8 GB. Undefined = no chunking. */
export function chunkCount(frames:number,width:number,height:number,headroom:number):number|undefined{
 const n=Math.round(((frames*width*height)/120_000_000)**1.3*0.5*headroom);
 return n>1?Math.min(16,n):undefined;
}
