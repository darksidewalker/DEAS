import { audioOnlyCanvas, chunkCount, type AudioOnly, type H3Scaling, isH3Video, rtxPostRefusedLeg, videoFrames, type H3LatentUpscale, type H3RegenerateUpscale, type VideoFamily, type VideoIntentV1, type VideoOutput, type VideoPost } from '../../lib/videoIntent';
import type { AbcSettings, AceStepFamily, MusicIntentV1, MusicPlanning } from '../../lib/musicIntent';
import type { AudioEnhanceIntent } from '../../lib/audioEnhance';
import { guidePlacements, joinedPrompt, storyTimelineBlock } from '../../lib/ltxTimeline';
import type { ContinuityPlan, nextStep } from '../../lib/continuity';
import type { DialTimeline } from '../../lib/dialCurve';
import { imageDialRows, withDials, withDialSourceFrames, type DialRow } from '../../lib/dials';
import { regionSpecs, type RegionRow } from '../../lib/regions';
import type { DiagnosticImageIntentV1, RunOptions } from '../../lib/execution';
import type { MultiPassBlock } from '../../lib/multiPass';
import type { LyingSigmaSettings } from '../../lib/lyingSigma';
import type { MediaItem } from '../../lib/media';
import type { ComponentSlot } from '../../lib/modelComponents';
import type { InputResize, Size } from '../../lib/resolution';
import type { H3FaceRefineBlock } from '../../lib/sam3';
import { parsePins, prunePins, type VariableLibrary, type WildcardRules } from '../../lib/wildcard';
import { visibleImages, type ImageLayer } from './imageEditor';
import { slotsOf, type RefMod, type VideoRef } from './ReferencesPanel';
import type { Family } from './workbenchFamilies';
import type { Lora, Pipeline, VideoPref } from './workbenchPrefs';

/**
 * Studio's intent builders as plain functions: every setting they read arrives in one snapshot object taken by Workbench when it calls
 * them. They read no React state and start nothing, so Run, the plan preview and tests build the same intent from the same values.
 */
type Prompts = { positive: string; negative: string };
interface SharedSettings {
 activeLoras:Lora[]; componentOverrides:Record<ComponentSlot,boolean>; checkpoint:string; seed:number; steps:number; cfg:number; sampler:string; scheduler:string;
 family?:Family; pipeline:Pipeline; textEncoder:string; vae:string;
 /** Set only when the saved size differs from `outputSize`, the rendered canvas. */ exactSize?:Size;
 /** Set only while Multi-pass is on and the family takes it. */ multiPass?:MultiPassBlock;
}
export interface ImageSettings extends SharedSettings {
 /** The prompts as sent (wildcard packs filled in); `positive`/`negative` are the typed ones, which decide the variable pins. */
 submittedPrompts:Prompts; positive:string; negative:string;
 /** Set only when a wildcard pack filled the prompts. */
 wildcardSeed?:number; wildcard:WildcardRules; wildcardEnabled:boolean; variables:VariableLibrary;
 /** A diffusion model with separate encoder/VAE files instead of a checkpoint. */
 split:boolean; dualClip:boolean; textEncoder2:string; audioVae:string;
 outputSize:Size; up:(size:Size)=>Size; upscaleModel:string; sigmas?:number[]; /** The end of the schedule the refine pass samples. */ refineTail?:number[]; refineDenoise:number; post:boolean; tiled:{tileWidth:number;tileHeight:number;overlap:number}|null;
 layers:ImageLayer[]; inputImage:string; strength:number; scaled:{size:Size;resize?:InputResize}|null; media:MediaItem|null;
 /** The file's name in a ComfyUI folder, or '' when it is outside them. */
 comfyName:(item:MediaItem|null)=>string;
 imageRefs:{item:MediaItem;strength:number}[]; referenceMethod?:Family['imagePrompting']; refVision:string; imageRefmods:RefMod[];
 h3Image:boolean; h3Director:boolean; h3Denoise:number; denoisePinned:boolean; video:VideoPref;
 /** H3 Image: Hi-Res Regenerate or the learned latent upscale, when one is on. */
 latentUpscale?:H3LatentUpscale|H3RegenerateUpscale;
 /** H3 Image: set only while automatic face refine is on. */
 faceRefine?:H3FaceRefineBlock;
 rtxStill?:DiagnosticImageIntentV1['rtxPost']; lyingSigma:LyingSigmaSettings; lyingSigmaActive:boolean; animaLoraRequested:boolean; mossSkip:string;
 /** Dial Rack rows of the selected image family; empty where the family has none. */
 dials:readonly DialRow[];
 /** Regional prompt boxes of a text-to-image run; empty where they cannot run. */
 regions:readonly RegionRow[];
 options?:RunOptions; previewOnly?:boolean;
}
export interface MusicSettingsSnapshot extends SharedSettings {
 textEncoder2:string; style:string; lyrics:string; planning:MusicPlanning; duration:{t2m:number;cover:number};
 generation:Extract<MusicIntentV1,{family:'yue2'}>['generation']; abc:AbcSettings; audioEncoder:string;
 /** YuE2 from a separate diffusion model, text encoder and VAE instead of an all-in-one checkpoint. */
 split?:boolean;
 /** ACE Music V1 Flash / ACE-Step, set for the selected family only; neither = YuE2. */
 flash?:{duration:number;abc:boolean}; ace?:{settings:Extract<MusicIntentV1,{family:AceStepFamily}>['ace'];duration:number;split:boolean};
 audioEnhance?:AudioEnhanceIntent;
}
export interface VideoSettings extends SharedSettings {
 submittedPrompts:Prompts; /** Set only when a wildcard pack filled the prompts. */ wildcardSeed?:number;
 audioVae:string; textProjection:string; spatialUpscaler:string; lowModel:string; outputSize:Size; fps:number; video:VideoPref; plan:ContinuityPlan;
 options?:RunOptions; chunkHeadroom?:number; /** The family's preview decoder, when Enhanced preview is on and available. */ enhancedPreview?:NonNullable<VideoIntentV1['enhancedPreview']>; videoPost?:VideoPost; audioEnhance?:AudioEnhanceIntent;
 h3Scaling:H3Scaling; frameVideo:boolean; firstFrame:MediaItem|null; lastFrame:MediaItem|null; media:MediaItem|null; videoSource:MediaItem|null; sourceAudio:boolean; sourceStrength:number; /** LTX: the source clip keeps its own sound. */ keepSourceAudio:boolean;
 refs:VideoRef[]; refmods:RefMod[];
 /** MiniMax H3: Hi-Res Regenerate or the learned latent upscale, when one is on. */
 latentUpscale?:H3LatentUpscale|H3RegenerateUpscale;
 /** LTX: the latent upscale model, when that is on. */
 ltxLatentModel?:string;
 /** Set only while automatic face refine is on. */
 faceRefine?:H3FaceRefineBlock; streamDecode:boolean; dials:readonly DialRow[]; dialSpan:DialTimeline;
 /** MiniMax H3: save the sound alone; '' or absent = a video. */
 audioOnly?:AudioOnly;
}
/** `only` = the refine/upscale pass alone on that image, without a first generation. */
export function imageIntent(s:ImageSettings,naming:string,out:VideoOutput,only?:{image:string;size:Size;upscaleOnly?:boolean},includeFaceRefine=true):DiagnosticImageIntentV1{
 const {activeLoras,componentOverrides,checkpoint,seed,steps,cfg,sampler,scheduler,submittedPrompts,positive,negative,wildcardSeed,wildcard,wildcardEnabled,variables,family,split,dualClip,textEncoder,textEncoder2,vae,audioVae,pipeline,outputSize,up,upscaleModel,sigmas,refineTail,refineDenoise,post,tiled,layers,inputImage,strength,scaled,media,comfyName,imageRefs,referenceMethod,refVision,imageRefmods,h3Image,h3Director,h3Denoise,denoisePinned,video,latentUpscale,faceRefine,rtxStill,lyingSigma,lyingSigmaActive,animaLoraRequested,mossSkip,options,previewOnly,multiPass}=s;
 // Like the LoRAs, the dials ride every pass of the picture; only the active rows are sent.
 const dials=imageDialRows(s.dials),regions=regionSpecs(s.regions);
 const target=up(only?only.size:outputSize);
 const refinePass=post&&!h3Image;
 const inputLayers=visibleImages(layers);
 const refineSigmas=only?.upscaleOnly?null:refineTail; // Upscale alone: no diffusion tail, the pass is resize + model upscale.
 const wiredWildcard:typeof wildcard=wildcardEnabled?{...wildcard,...(Object.keys(variables).length?{variables_json:JSON.stringify(variables),variable_selections:JSON.stringify(prunePins(negative,variables,prunePins(positive,variables,parsePins(wildcard.variable_selections))))}:{})}:wildcard;
 // MD-10 slice B: the h3 edit contract of the cond-node family (H3 Image) puts the picture to edit
 // first (<Picture 1>, the node's image_1); references follow. The video family keeps its own law
 // (edit picture rides `inputImage`), other methods keep the reference list exactly as it was.
 const refImages=referenceMethod==='minimax-h3'&&family?.condNode&&media?.path?[comfyName(media)||media.path!,...imageRefs.map(r=>comfyName(r.item)||r.item.path!)]:imageRefs.map(r=>comfyName(r.item)||r.item.path!);
 const common={recipeId:'checkpoint-text-to-image-diagnostic',version:1,...(lyingSigmaActive&&!only?{lyingSigma:{...lyingSigma}}:{}),...(animaLoraRequested?{animaLoraRemap:true}:{}),...(Object.values(componentOverrides).some(Boolean)?{componentOverrides:{...componentOverrides}}:{}),positivePrompt:submittedPrompts.positive,negativePrompt:submittedPrompts.negative,checkpoint,seed,cfg,sampler,scheduler,outputPrefix:naming,...(wildcardSeed!==undefined?{wildcardSeed}:{}),...(wildcardEnabled?{wildcard:wiredWildcard}:{}),...(activeLoras.length?{loras:activeLoras}:{}),...(dials.length?{dials}:{}),...(split&&family?.clipType?{diffusion:{textEncoder,...(dualClip&&textEncoder2?{textEncoder2}:{}),clipType:family.clipType,vae,family:family.id}}:{}),...(family?{family:family.id}:{}),...(family?.id==='moss-image'&&mossSkip.trim()?{skipLayers:mossSkip.trim()}:{}),...(h3Image?{h3Edit:{shiftVideo:video.shiftVideo,shiftAudio:video.shiftAudio,...(h3Director?{ref2img:true,audioVae,...(imageRefmods.length?{refmods:imageRefmods.map((r,n)=>({slot:n+1,name:r.name,strength:r.strength,...(r.description?{description:r.description}:{})}))}:{})}:{})},...(latentUpscale&&!only?{latentUpscale}:{})}:{}),...(refImages.length&&referenceMethod?(referenceMethod==='revision'?{imageReference:{visionModel:refVision,images:imageRefs.map(r=>({image:comfyName(r.item)||r.item.path!,strength:r.strength}))}}:{nativeImageReference:{method:referenceMethod,images:refImages}}):{}),...(options?{options}:{}),...(previewOnly&&!only?{previewOnly:true as const}:{}),...(out.imageFormat!=='png'||out.imageCompression!==44?{imageFormat:out.imageFormat,imageCompression:out.imageCompression}:{})} as const;
 const resized=!!upscaleModel||target.width!==only?.size.width||target.height!==only?.size.height;
 if(only)return Object.freeze({...common,width:target.width,height:target.height,steps:refineSigmas?refineSigmas.length-1:steps,...(refineSigmas?{sigmas:refineSigmas}:{}),inputImage:only.image,denoise:only.upscaleOnly?0:refineDenoise,...(resized?{inputResize:{...target,crop:'disabled' as const}}:{}),...(upscaleModel?{upscaleModel}:{})});
 // The FULL image row. W1 leg law (mirror: `jobs_video_post::rtx_post_leg_refusal`, both walls): the engine
 // refuses `rtxPost` beside refine / inputResize / inpaintCrop / a reshaping latentUpscale, so a composed
 // run strips the stage exactly like the `only` arm and AutoRefine drop it. The inpaint crop leg rides the
 // run row (it needs the editor's mask bounds), where `run` re-checks the composed row with the same mirror.
 const row={...common,...(h3Image&&includeFaceRefine&&faceRefine?{faceRefine:{...faceRefine}}:{}),width:outputSize.width,height:outputSize.height,...(s.exactSize?{exactSize:s.exactSize}:{}),steps:sigmas?sigmas.length-1:steps,...(sigmas?{sigmas}:{}),...(regions.length&&pipeline!=='i2i'?{regions}:{}),...(pipeline==='i2i'?{inputImage,denoise:h3Image?(denoisePinned?1:h3Denoise):strength,...(!h3Director&&scaled?.resize?{inputResize:scaled.resize}:{}) /* the Director composes no resize leg: its timeline places the picture on the canvas (door and compile refuse `inputResize` beside `ref2img`), so the forced 'target' sizing chooses the canvas but never a resize */,...(inputLayers.length?{inputLayers}:{})}:{}),...(multiPass?{multiPass}:{}),...(refinePass?{refine:{...target,denoise:refineDenoise,...(upscaleModel?{upscaleModel}:{}),...(refineSigmas?{sigmas:refineSigmas}:{}),...(tiled?{tiled}:{})}}:{})} as DiagnosticImageIntentV1;
 return Object.freeze(rtxStill&&!rtxPostRefusedLeg(row)?{...row,rtxPost:rtxStill}:row);
}
/** Music intent from the independent music state only (no image `common` spread); `sourceAudio` is the uploaded name for covers. */
export function musicIntent(s:MusicSettingsSnapshot,naming:string,capturedSeed:number,sourceAudio?:string):MusicIntentV1{
 const {activeLoras,componentOverrides,checkpoint,steps,cfg,sampler,scheduler,pipeline,family,textEncoder,textEncoder2,vae,style,lyrics,planning,duration,generation,abc,audioEncoder,split,flash,ace,audioEnhance}=s;
 if(flash)return {recipeId:'music-generation',version:1,family:'ace-music-flash',mode:'t2m',style,lyrics,seed:capturedSeed,maxDuration:flash.duration,abc:flash.abc,checkpoint,outputPrefix:naming,...(audioEnhance?{audioEnhance}:{})};
 if(ace)return {recipeId:'music-generation',version:1,family:family!.id as AceStepFamily,checkpoint,...(Object.values(componentOverrides).some(Boolean)?{componentOverrides:{...componentOverrides}}:{}),mode:'t2m',planning:'off',style,lyrics,seed:capturedSeed,maxDuration:ace.duration,steps,cfg,sampler,scheduler,outputPrefix:naming,ace:structuredClone(ace.settings),...(ace.split?{diffusion:{textEncoder,textEncoder2,vae}}:{}),...(activeLoras.length?{loras:activeLoras}:{}),...(audioEnhance?{audioEnhance}:{})};
 const base={recipeId:'music-generation',version:1,family:'yue2',checkpoint,style,lyrics,seed:capturedSeed,steps,cfg,sampler,scheduler,generation:structuredClone(generation),outputPrefix:naming,...(split?{diffusion:{textEncoder,vae},...(Object.values(componentOverrides).some(Boolean)?{componentOverrides:{...componentOverrides}}:{})}:{}),...(audioEnhance?{audioEnhance}:{})} as const;
 if(pipeline==='cover')return {...base,mode:'cover',planning:'melody',maxDuration:duration.cover,sourceAudio:sourceAudio??'',audioEncoder};
 return planning==='off'?{...base,mode:'t2m',planning:'off',maxDuration:duration.t2m}:{...base,mode:'t2m',planning,maxDuration:duration.t2m,abc:structuredClone(abc)};
}
/** `cont` = the continuity planner step to build; `nameOf` turns a dock file into the name the backend will read. */
/** Without a picture there is nothing to preview, upscale, fix or sample again, and a small canvas gains nothing from Speed. */
function soundOnly(s:VideoSettings,audioOnly:AudioOnly):VideoSettings{
 const {speed:_speed,...rest}=s.options??{};
 return {...s,outputSize:audioOnlyCanvas(audioOnly,s.outputSize),exactSize:undefined,multiPass:undefined,enhancedPreview:undefined,videoPost:undefined,latentUpscale:undefined,faceRefine:undefined,streamDecode:false,options:Object.keys(rest).length?rest:undefined};
}
export function videoIntent(s:VideoSettings,vf:VideoFamily,naming:string,out:VideoOutput,nameOf:(item:MediaItem,force?:boolean)=>string,cont:ReturnType<typeof nextStep>=null):VideoIntentV1{
 const audioOnly=isH3Video(vf)?s.audioOnly:undefined;
 if(audioOnly)s=soundOnly(s,audioOnly);
 const {activeLoras,componentOverrides,checkpoint,seed,steps,cfg,sampler,scheduler,submittedPrompts,wildcardSeed,family,textEncoder,vae,audioVae,textProjection,spatialUpscaler,lowModel,pipeline,outputSize,fps,video,plan,options,chunkHeadroom,enhancedPreview,videoPost,audioEnhance,h3Scaling,frameVideo,firstFrame,lastFrame,media,videoSource,sourceAudio,sourceStrength,keepSourceAudio,refs,refmods,latentUpscale,ltxLatentModel,faceRefine,streamDecode,dials,dialSpan,multiPass}=s;
 const seconds=cont&&plan.steps[cont.index]?plan.steps[cont.index].seconds:video.seconds;
 const count=videoFrames(vf,seconds,fps);
 // An LTX continuation samples its pinned tail plus the new frames (both 8k+1 grids, so the sum is 8k+1 again).
 const ltxOverlap=plan.ltxOverlapFrames??25,ltxContinues=vf==='ltx-2'&&!!cont?.continuity.sourceId,windowFrames=ltxContinues?count-1+ltxOverlap:count;
 const chunks=chunkHeadroom?chunkCount(windowFrames,outputSize.width,outputSize.height,chunkHeadroom):undefined;
 const {imageFormat,imageCompression,...output}=out;void imageFormat;void imageCompression;
 const base={recipeId:'video-generation',version:1,...(Object.values(componentOverrides).some(Boolean)?{componentOverrides:{...componentOverrides}}:{}),positivePrompt:submittedPrompts.positive,negativePrompt:submittedPrompts.negative,...(wildcardSeed!==undefined?{wildcardSeed}:{}),model:checkpoint,textEncoder,vae,seed,width:outputSize.width,height:outputSize.height,...(s.exactSize?{exactSize:s.exactSize}:{}),frames:windowFrames,frameRate:fps,steps,cfg,sampler,scheduler,outputPrefix:naming,output,
  ...(activeLoras.length?{loras:activeLoras}:{}),...(options?{options}:{}),...(chunks?{chunks}:{}),...(enhancedPreview?{enhancedPreview}:{}),...(videoPost?{videoPost}:{}),...(vf!=='wan'&&audioEnhance?{audioEnhance}:{})} as const;
  let intent:VideoIntentV1;
  // The Director's default canvas fit for DEAS stays implicit, so unchanged intents stay byte-identical.
  const scaling={inputScaling:h3Scaling}; // Always sent; default Fill and crop (matches the Rust fallback). Auto only preserves aspect when the canvas aspect already equals the frame aspect — core MiniMaxH3ImageToVideo plain-stretches the first_frame onto the canvas.
  const last=frameVideo&&lastFrame?.path?{lastFrame:nameOf(lastFrame)}:{};
  // Dock files outside the ComfyUI input/output folders (and every video, which core LoadVideo reads from the input root) are copied there.
  if(vf==='ltx-2'){
   const source=videoSource?.path&&!ltxContinues?{sourceVideo:nameOf(videoSource,true)}:{};
   // Reference images a storyboard segment pins take that segment's first/last frame; the others keep their own second.
   const placed=guidePlacements(cont?plan.steps[cont.index]?.segments??[]:[],fps,ltxContinues?ltxOverlap:0,windowFrames);
   const placedPaths=new Set(placed.map(p=>p.path));
   // An unpinned reference's second counts from the first NEW frame: a continuation's window starts with the pinned overlap.
   const keyframes=[...refs.filter(r=>!placedPaths.has(r.item.path??'')).map(r=>({image:nameOf(r.item),frame:Math.min(windowFrames-1,(ltxContinues?ltxOverlap:0)+Math.round(r.second*fps)),strength:r.strength})),
    ...placed.flatMap(p=>{const r=refs.find(x=>x.item.path===p.path);return r?[{image:nameOf(r.item),frame:p.frame,strength:r.strength}]:[];})];
   const action=cont&&plan.steps[cont.index]?.action.trim();
   const relay=storyTimelineBlock(cont?plan.steps[cont.index]:undefined,plan.ltxEpsilon);
   // A one-segment generation adds its prompt after the main (dock) prompt; an empty one uses the main prompt alone.
   intent={...base,...(action?{positivePrompt:joinedPrompt(submittedPrompts.positive,action)}:{}),...(firstFrame?.path&&!ltxContinues?{firstFrame:nameOf(firstFrame)}:{}),...last,...source,family:'ltx-2',...(ltxLatentModel!==undefined?{latentUpscale:{model:ltxLatentModel,scale:2 as const}}:{}),ltx:{...(family?.textProjections?{textProjection}:{}),audioVae,passes:video.passes,...(video.passes>1?{spatialUpscaler}:{}),
    ...(keyframes.length?{keyframes}:{}),...('sourceVideo' in source?{sourceStrength,...(keepSourceAudio?{keepSourceAudio:true as const}:{})}:{}),...(cont?{continuity:{session:cont.continuity.session,sourceId:cont.continuity.sourceId,capture:true,...(ltxContinues?{overlapFrames:ltxOverlap}:{}),...(ltxContinues&&plan.outputMode==='segment'?{outputMode:'segment' as const}:{})}}:{}),...(relay?{timeline:relay}:{})}};
  }
  else if(vf==='wan')intent={...base,firstFrame:firstFrame?.path?nameOf(firstFrame):'',...last,family:'wan',wan:{lowModel,shiftHigh:video.shiftHigh,shiftLow:video.shiftLow,refinerStep:video.refinerStep}};
  else if(pipeline==='v2v'||pipeline==='ref2v'){
   // H3 has no video-to-video mode: both run REF2VA, the source video (with or without its sound) as a video reference.
   const includeReferences=!cont?.continuity.sourceId||!!plan.useReferences;
   const picks:VideoRef[]=!includeReferences?[]:pipeline==='v2v'&&media?[{item:media,second:0,strength:1,mediaMode:sourceAudio?'video_audio':'video'}]:refs;
   const slots=slotsOf(picks);
   const items=picks.map((r,i)=>({type:r.item.media as 'image'|'video'|'audio',file:nameOf(r.item,true),slot:slots[i],...(r.item.media==='video'?{mediaMode:r.mediaMode}:{}),
    ...(r.item.media!=='image'&&r.trimStart!==undefined?{trimStart:r.trimStart}:{}),...(r.item.media!=='image'&&r.trimEnd!==undefined?{trimEnd:r.trimEnd}:{}),...(r.item.media==='audio'&&r.soundtrack&&!cont?.continuity.sourceId?{soundtrack:true as const}:{})}));
   intent={...base,family:vf,h3:{mode:'REF2VA',audioVae,shiftVideo:video.shiftVideo,shiftAudio:video.shiftAudio,references:[],media:items,...scaling,...(cont?{continuity:{...cont.continuity,...(cont.continuity.sourceId?{durationSeconds:seconds}:{})}}:{}),
    ...(includeReferences&&pipeline==='ref2v'&&refmods.length?{refmods:refmods.map((r,i)=>({slot:i+1,name:r.name,strength:r.strength,...(r.description.trim()?{description:r.description.trim()}:{})}))}:{})}};
  }
  else{
   // The Director owns H3 references; they must live in the backend input folder, so dock files are copied there explicitly.
   const refs:{slot:0|1;image:string}[]=[];
   if(firstFrame?.path)refs.push({slot:0,image:nameOf(firstFrame,true)});
   if(lastFrame?.path)refs.push({slot:1,image:nameOf(lastFrame,true)});
   const mode=refs.length===0?'T2VA':refs.length===2?'FL2VA':refs[0].slot===0?'I2VA':'L2VA';
   intent={...base,family:vf,h3:{mode,audioVae,shiftVideo:video.shiftVideo,shiftAudio:video.shiftAudio,references:refs,...(cont?{continuity:cont.continuity}:{}),...(refs.length?scaling:{})}};
  }
  if(vf==='minimax-h3'&&intent.family==='minimax-h3'&&latentUpscale)intent={...intent,latentUpscale};
  if(isH3Video(vf)&&faceRefine)intent={...intent,faceRefine};
  if((vf==='minimax-h3'||vf==='ltx-2'||vf==='wan')&&streamDecode)intent={...intent,streamDecode:true};
  if(vf!=='ltx-2'&&multiPass)intent={...intent,multiPass};
  if(audioOnly&&'h3' in intent)intent={...intent,h3:{...intent.h3,audioOnly:true}};
  intent=withDials(intent,dials);
  // A step that pins a clip whose frame count the rack's lanes were laid out with: on a plan that continues a clip whose count the plan
  // holds, the picked clip's plus every finished step's extension; on a plan that starts the piece, the take's frames plus every finished
  // step's extension. Send it for native to confirm against the session list.
  if(cont&&(dialSpan.basis==='planContinued'||dialSpan.basis==='plan'))intent=withDialSourceFrames(intent,dialSpan.window?.source);
  return intent;
}
