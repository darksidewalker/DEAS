import { type H3LatentAdvanced,type H3RegenerateTarget,h3RegenerateTargets,regenerateStartOf,REGENERATE_DEFAULT_START,REGENERATE_FULL_START,type VideoFamily,type H3Scaling } from '../../lib/videoIntent';
import { type RecipeAllowlist } from '../../lib/execution';
import { type LocalModel } from '../../lib/models';
import { type SelectedLora } from './LoraSetsDialog';
import { type FaceRefineSettings } from './Sam3VideoControls';
import { musicBounds,musicMaxDuration,type AbcSettings,type MusicGenerationSettings } from '../../lib/musicIntent';

/** Remembered video controls; family rows read only their own keys. */
export interface VideoPref { seconds:number; fps:number; passes:1|2|3; upscaler:string; shiftHigh:number; shiftLow:number; refinerStep:number; shiftVideo:number; shiftAudio:number; audioVae:string; textProjection:string }
export interface LatentPref {enabled:boolean;model:string;scale:number;steps:number;denoise:number;advanced?:H3LatentAdvanced}
export const defaultLatent:LatentPref={enabled:false,model:'',scale:2,steps:1,denoise:0.2};
export const isLatentPref=(v:unknown):v is LatentPref=>{const p=v as LatentPref;return !!p&&typeof p.enabled==='boolean'&&typeof p.model==='string'&&[p.scale,p.steps,p.denoise].every(Number.isFinite)&&p.denoise>=0&&p.denoise<=1&&(p.advanced?.sharpness===undefined||Number.isInteger(p.advanced.sharpness)&&p.advanced.sharpness>=1&&p.advanced.sharpness<=6);};
/** H3 Hi-Res Regenerate card; `model` is the latent upscaler (the card's own diffusion model is not offered yet). */
/** `denoise` is Hi-Res's own (0.3.63); a pref without it was saved while denoise was shared and tiling defaulted on. */
/** `start` = Hi-Res start noise (node pack 0.5.68 `refine_start`; 0 = upscale only, 0.909375 = the full published recipe). `v:3` prefs carry it; older ones held a step-selecting `denoise` (`v:2` under the short-lived 0.33 default). */
export interface RegeneratePref {enabled:boolean;lora:string;target:H3RegenerateTarget;model:string;spatialTiling:boolean;temporalChunking?:boolean;strength?:number;denoise?:number;start?:number;v?:2|3}
// Start noise 0.6 = 0.1 under the measured sweet spot 0.70: composition held to 0.70 and moved from 0.75 on three clips; the published
// 3-step recipe (0.909) re-draws most of the frame and invented a figure in a lightning flash (A/B 2026-12-05).
export const defaultRegenerate:RegeneratePref={enabled:false,lora:'',target:'2K',model:'',spatialTiling:false,start:REGENERATE_DEFAULT_START,v:3};
/** Older prefs move to a start noise once: a default (1 before 0.3.88, 0.33 in its builds, none before 0.3.63) takes 0.6, a chosen
 * value the first sigma of the schedule tail it ran; pre-0.3.63 prefs also turn spatial tiling off. Every read carries `v:3`. */
export const currentRegenerate=(p:RegeneratePref):RegeneratePref=>{
 if(p.v===3&&p.start!==undefined)return p;
 const {denoise,...rest}=p;
 const fallback=denoise===undefined||(p.v===undefined&&denoise===1)||(p.v===2&&denoise===0.33);
 return {...rest,...(denoise===undefined?{spatialTiling:false}:{}),start:fallback?REGENERATE_DEFAULT_START:regenerateStartOf({denoise}),v:3};
};
export const isRegeneratePref=(v:unknown):v is RegeneratePref=>{const p=v as RegeneratePref;return !!p&&typeof p.enabled==='boolean'&&typeof p.lora==='string'&&typeof p.model==='string'&&typeof p.spatialTiling==='boolean'&&h3RegenerateTargets.includes(p.target)&&(p.strength===undefined||Number.isFinite(p.strength)&&p.strength>=0&&p.strength<=2)&&(p.denoise===undefined||Number.isFinite(p.denoise)&&p.denoise>=0&&p.denoise<=1)&&(p.start===undefined||Number.isFinite(p.start)&&p.start>=0&&p.start<=REGENERATE_FULL_START)&&(p.v===undefined||p.v===2||p.v===3);};
export const latentModels=(family:VideoFamily|undefined,allow:RecipeAllowlist|null)=>(family==='minimax-h3'?allow?.h3LatentUpscaleModels:allow?.latentUpscaleModels)?.filter(m=>{
 const file=m.split(/[/\\]/).pop()!.toLowerCase();
 return /\.(safetensors|sft)$/.test(m)&&(family==='minimax-h3'?!/ltx/i.test(m):file.startsWith('ltx')&&file.includes('spatial')&&file.includes('upscal'));
})??[];
export const defaultLayout={settings:272,queue:152,dock:220};
export const defaultVideo:VideoPref={seconds:5,fps:24,passes:1,upscaler:'',shiftHigh:5,shiftLow:5,refinerStep:2,shiftVideo:10,shiftAudio:3,audioVae:'',textProjection:''};
export const isVideoPref=(v:unknown):v is VideoPref=>{const o=v as VideoPref;return !!o&&typeof o==='object'&&Object.keys(defaultVideo).every(k=>typeof (o as unknown as Record<string,unknown>)[k]===typeof (defaultVideo as unknown as Record<string,unknown>)[k])&&[1,2,3].includes(o.passes);};
export const modelCategories=['checkpoints','diffusion_models','unet'];
export const supportedModelFormat=(m:LocalModel)=>/\.(safetensors|sft|ckpt|pt|pth|gguf)$/i.test(m.name);
// LoRAs stay safetensors-only: a GGUF LoRA needs a proven LoRA loader first.
export const supportedLoraFormat=(m:LocalModel)=>/\.safetensors$/i.test(m.name);
export type Lora=SelectedLora&{target?:'high'|'low'};
/** Last strength per LoRA (backend name key), so switching a LoRA off and on again keeps it; 1 is not stored. */
export const LORA_STRENGTH_MEMORY=256;
export const isLoraStrengths=(v:unknown):v is Record<string,number>=>!!v&&typeof v==='object'&&!Array.isArray(v)&&Object.keys(v).length<=LORA_STRENGTH_MEMORY&&Object.values(v).every(x=>typeof x==='number'&&Number.isFinite(x)&&Math.abs(x)<=10);
export const isLoras=(v:unknown):v is Lora[]=>Array.isArray(v)&&v.every(l=>l&&typeof l.name==='string'&&typeof l.strength==='number'&&(l.enabled===undefined||typeof l.enabled==='boolean')&&(l.target===undefined||l.target==='high'||l.target==='low'));
export const isFaceRefineSettings=(v:unknown):v is FaceRefineSettings=>!!v&&typeof v==='object'&&typeof (v as FaceRefineSettings).auto==='boolean'&&typeof (v as FaceRefineSettings).prompt==='string'&&(['denoise','cropFactor','feather'] as const).every(k=>typeof (v as FaceRefineSettings)[k]==='number')&&((v as FaceRefineSettings).minFace===undefined||typeof (v as FaceRefineSettings).minFace==='number')&&((v as FaceRefineSettings).primaryOnly===undefined||typeof (v as FaceRefineSettings).primaryOnly==='boolean');
/** Locale keys of the Director scaling modes (shared with the image input-scaling labels). */
export const h3ScalingKey:Record<H3Scaling,string>={Off:'off',Auto:'h3auto',Target:'target',Fit:'fit','Fill and crop':'crop','Fit and pad':'pad','Long side with divisible crop':'long'};
export const videoPipelines:readonly string[]=['t2v','i2v','v2v','ref2v'];
export const outputKind=(p:string)=>videoPipelines.includes(p)?'video':p==='t2m'||p==='cover'?'music':'image';
/** One Image pipeline: t2i/i2i stay internal ids (intents, projects, history) and share one draft; the picture to edit decides which. */
export const isImagePipe=(p:string)=>p==='t2i'||p==='i2i';
export const draftPipe=(p:string)=>p==='i2i'?'t2i':p==='cover'?'t2m':videoPipelines.includes(p)?'t2v':p;
export const randomSeed=()=>Math.floor(Math.random()*2**32);
export const isSeed=(v:unknown):v is number=>typeof v==='number'&&Number.isSafeInteger(v)&&v>=0;
export const isWildcardSeed=(v:unknown):v is number=>isSeed(v)&&v<=0xffffffff;
export const isSeeds=(v:unknown):v is number[]=>Array.isArray(v)&&v.length<=10&&v.every(isSeed);
export const dockTabs=['media','models','loras','notes','presets','wildcards','post','options'] as const;
/** Pipeline taxonomy. `t2i`/`i2i` (images) and `t2v`/`i2v` (LTX, Wan, MiniMax H3 per family data) have native recipes; `v2v`/`ref2v` stay listed but disabled. */
export const pipelines=['t2i','i2i','t2v','i2v','v2v','ref2v','t2m','cover'] as const;
export type Pipeline=typeof pipelines[number];
export const inBounds=<T,>(bounds:Record<keyof T&string,readonly [number,number,boolean]>)=>(v:unknown):v is T=>!!v&&typeof v==='object'&&Object.keys(bounds).every(k=>{const n=(v as Record<string,unknown>)[k];const [min,max,integer]=bounds[k as keyof T&string];return typeof n==='number'&&n>=min&&n<=max&&(!integer||Number.isInteger(n));});
export const isAbc=inBounds<AbcSettings>(musicBounds.abc);
export const isMusicGeneration=inBounds<MusicGenerationSettings>(musicBounds.generation);
export const isMusicDuration=(v:unknown):v is {t2m:number;cover:number}=>!!v&&typeof v==='object'&&(['t2m','cover'] as const).every(k=>{const n=(v as Record<string,unknown>)[k];return typeof n==='number'&&n>=musicMaxDuration.step&&n<=musicMaxDuration.limit;});
/** Edits of the shown image: plain image-to-image (`resample`) or inpaint; refine/upscale live in the Post-Processing tab. */
export const editModes=['resample','inpaint'] as const;
