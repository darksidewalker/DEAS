import { h3LatentDefaults, h3LatentChanged, h3RegenerateTargets, isVideoPost, type DeropeBlock, type H3LatentAdvanced, type H3LatentUpscale, type H3RegenerateUpscale, type VideoPost } from './videoIntent.ts';
import { isFaceRefineBlock, type H3FaceRefineBlock } from './sam3.ts';
import type { RunOptions } from './execution.ts';

/**
 * Settings of a video's stages read from its embedded graph (PLAN D-09). Every stage must hang on the frames or the latent of the read
 * sampler, along the wiring DEAS itself emits; anything else is named in `skipped`, never guessed.
 */
export interface VideoStages {
 /** MiniMax H3: the sigma shifts and how references fit the canvas. */
 shiftVideo?:number;shiftAudio?:number;audioVae?:string;inputScaling?:string;
 /** Wan 2.2: the low-noise model, both shifts and the step it takes over at. */
 lowModel?:string;shiftHigh?:number;shiftLow?:number;refinerStep?:number;
 options?:RunOptions;
 /** `null` = a DEAS H3 graph that ran none. */
 latentUpscale?:H3LatentUpscale|H3RegenerateUpscale|null;
 faceRefine?:H3FaceRefineBlock|null;
 /** `null` = a DEAS graph without a post stage. */
 videoPost?:VideoPost|null;
 /** RelayVSR of `videoPost` without its ×2/×4: that is a property of the files, so whoever has their inventory completes it (`withRelayScale`). */
 relayVsr?:RelayFiles;
}
export type RelayFiles=Omit<NonNullable<VideoPost['relayVsr']>,'scale'>;
type RelayInventory={readonly models:readonly {readonly name:string;readonly scale:number}[];readonly vaes:readonly {readonly name:string;readonly scale:number}[]};
/** The stage, when both files are here and their headers agree on the scale. */
export function withRelayScale(files:RelayFiles,inventory:RelayInventory|undefined):VideoPost['relayVsr'] {
 const scaleOf=(list:RelayInventory['models']|undefined,name:string)=>list?.find(f=>normalized(f.name)===normalized(name))?.scale;
 const scale=scaleOf(inventory?.models,files.model);
 return (scale===2||scale===4)&&scaleOf(inventory?.vaes,files.vae)===scale?{scale,...files}:undefined;
}
const normalized=(name:string)=>name.replaceAll('\\','/');
type Node={class_type?:unknown;inputs?:unknown};
type Inputs=Record<string,unknown>;
const num=(v:unknown)=>typeof v==='number'&&Number.isFinite(v)?v:undefined;
const str=(v:unknown)=>typeof v==='string'&&v?v:undefined;
/** `DaSiWaH3TiledUpscale` input of each advanced latent upscale setting (`H3_LATENT_ADVANCED_INPUTS` in jobs_video.rs). */
const advancedInputs:Record<keyof H3LatentAdvanced,string>={cfg:'cfg',scheduler:'scheduler',precision:'upscale_precision',memoryBudgetMb:'memory_budget_mb',spatialTiling:'spatial_tiling',temporalChunking:'temporal_chunking',spikeGuard:'spike_guard',guardSensitivity:'guard_sensitivity',guardStrength:'guard_strength',guardMode:'guard_mode',memoryPlanning:'enforce_memory_budget',memoryReservePct:'memory_reserve_pct',continuitySoftRefine:'continuity_soft_refine',continuityMaskStrength:'continuity_mask_strength',sharpness:'upscale_sharpness',temporalJoin:'temporal_join',tileReferences:'tile_references',weightResidency:'weight_residency',maxResidentGb:'max_resident_gb'};
/** Inputs that carry the frames or the latent from one DEAS stage to the next. */
const carriers=['images','image','image1','image2','pixels','samples','sampled','latent','latent_image','video_latent','av_latent','lq_images','value' /* DEAS_RamReserve, put in at submission */];

/** `samplerKey` = the sampler the settings are read from, `model` = what it samples, `guide` = its conditioning node's inputs. */
export function videoStages(graph:Record<string,unknown>,samplerKey:string,model:unknown,guide:Inputs):{stages:VideoStages;skipped:string[]} {
 const at=(link:unknown):[string,Node]|undefined=>Array.isArray(link)&&link.length===2&&typeof link[0]==='string'&&Object.hasOwn(graph,link[0])?[link[0],graph[link[0]] as Node]:undefined;
 const inputs=(n:Node|undefined):Inputs=>n&&typeof n.inputs==='object'&&n.inputs?n.inputs as Inputs:{};
 const linked=(link:unknown,type:string)=>{const n=at(link)?.[1];return n?.class_type===type?inputs(n):undefined;};
 const skipped:string[]=[],stages:VideoStages={};
 const derives=(key:string,seen=new Set<string>()):boolean=>{
  if(key===samplerKey)return true;
  if(seen.has(key))return false;seen.add(key);
  const i=inputs(graph[key] as Node);
  return carriers.some(name=>{const next=at(i[name]);return !!next&&derives(next[0],seen);});
 };
 /** The one node of these classes that works on this sampler's result; several = ambiguous. */
 const stage=(name:string,...types:string[])=>{
  const found=Object.entries(graph).filter(([key,n])=>types.includes(String((n as Node)?.class_type))&&key!==samplerKey&&derives(key));
  if(found.length>1){skipped.push(name);return undefined;}
  return found[0]?{key:found[0][0],type:String((found[0][1] as Node).class_type),inputs:inputs(found[0][1] as Node)}:undefined;
 };
 // The model chain in front of the sampler: shifts and the Options patches.
 const options:Record<string,unknown>={};let link=model;
 for(let depth=0;depth<64;depth++){
  const n=at(link)?.[1];if(!n)break;
  const p=inputs(n);
  if(n.class_type==='MiniMaxH3SigmaShift'){stages.shiftVideo=num(p.shift_video);stages.shiftAudio=num(p.shift_audio);}
  if(n.class_type==='ModelSamplingSD3')stages.shiftHigh=num(p.shift);
  if(n.class_type==='BlockSparseAttention'&&p.selection==='sol-attn')options.speed=p.deas_speed==='overdrive'?'overdrive':'fast';
  if(n.class_type==='BlockSparseAttention'&&p.selection==='spark-attn')options.speed='fast';
  if(n.class_type==='ModelAttentionBackend')options.attention=str(p.attention);
  if(n.class_type==='PathchSageAttentionKJ')options.sage=str(p.sage_attention);
  if(n.class_type==='TorchCompileModel')options.compile=str(p.backend);
  if((n.class_type==='EasyCache'||n.class_type==='LazyCache')&&num(p.reuse_threshold)!==undefined)options.cache={node:n.class_type,threshold:p.reuse_threshold};
  link=n.class_type==='MiniMaxH3Director'?p.ref2va_model??p.fl2va_model:p.model;
 }
 const tiled=Object.entries(graph).find(([key,n])=>(n as Node)?.class_type==='VAEDecodeTiled'&&derives(key));
 if(tiled)options.vaeTile=num(inputs(tiled[1] as Node).tile_size);
 const used=Object.fromEntries(Object.entries(options).filter(([,v])=>v!==undefined));
 if(Object.keys(used).length)stages.options=used as RunOptions;
 // Wan 2.2 runs a second sampler on the first one's latent.
 const low=Object.entries(graph).filter(([key,n])=>(n as Node)?.class_type==='KSamplerAdvanced'&&at(inputs(n as Node).latent_image)?.[0]===samplerKey&&key!==samplerKey);
 if(low.length===1){
  const p=inputs(low[0][1] as Node),shift=linked(p.model,'ModelSamplingSD3');
  stages.shiftLow=num(shift?.shift);stages.refinerStep=num(p.start_at_step);
  let next=shift?.model??p.model;
  for(let depth=0;depth<64;depth++){const n=at(next)?.[1];if(!n)break;const i=inputs(n);if(n.class_type==='UNETLoader'||n.class_type==='UnetLoaderGGUF'){stages.lowModel=str(i.unet_name);break;}next=i.model;}
 }
 // DEAS's H3 graph always prepares the sampled latent through this node: with it, a missing stage was off.
 const h3=!!stage('h3','DaSiWaH3ContinuitySegmentPrepare');
 // Only a graph saved by DEAS's own savers says that a stage it lacks was off; another author's may do the same with other nodes.
 const ours=h3||Object.entries(graph).some(([key,n])=>/^(DaSiWa_EnhancedVideoCombine|DEAS_\w+Save)$/.test(String((n as Node)?.class_type))&&derives(key));
 stages.audioVae=str(linked(guide.audio_vae,'VAELoader')?.vae_name);
 const director=linked(guide.guide,'MiniMaxH3Director');
 try{stages.inputScaling=str(JSON.parse(String(director?.timeline_data??'{}'))?.resolution?.input_scaling);}catch{/* no timeline */}
 const upscale=stage('latentUpscale','DaSiWaH3TiledUpscale','DaSiWaH3HiResRegenerate');
 if(upscale){
  const p=upscale.inputs,file=str(p.upscale_model);
  if(upscale.type==='DaSiWaH3TiledUpscale'){
   const [scale,steps,denoise]=[num(p.scale),num(p.steps),num(p.denoise)];
   const advanced=Object.fromEntries(Object.entries(advancedInputs).flatMap(([key,input])=>typeof p[input]===typeof h3LatentDefaults[key as keyof H3LatentAdvanced]?[[key,p[input]]]:[]));
   if(file&&scale!==undefined&&steps!==undefined&&denoise!==undefined)stages.latentUpscale={model:file,scale,steps,denoise,...(h3LatentChanged(advanced)?{advanced:h3LatentChanged(advanced)}:{})};
   else skipped.push('latentUpscale');
  }else{
   const lora=str(p.lora_name),target=h3RegenerateTargets.find(t=>t===p.target),start=num(p.refine_start);
   if(file&&lora&&target)stages.latentUpscale={model:file,regenerate:{lora,target,strength:num(p.strength)??1,...(num(p.denoise)!==undefined?{denoise:num(p.denoise)}:{}),...(start?{start}:{}),...(num(p.upscale_sharpness)!==undefined?{sharpness:num(p.upscale_sharpness)}:{}),spatialTiling:p.spatial_tiling!==false,...(p.temporal_chunking===false?{temporalChunking:false}:{})}};
   else skipped.push('latentUpscale');
  }
 }else if(h3&&!skipped.includes('latentUpscale'))stages.latentUpscale=null;
 const face=stage('faceRefine','DEAS_H3FaceRefine','DEAS_H3FaceRefineSave');
 if(face){
  const p=face.inputs,split=linked(p.sigmas,'SplitSigmasDenoise');
  const conditioning=inputs(at(inputs(at(p.guider)?.[1]).conditioning)?.[1]);
  const block={samCheckpoint:linked(p.sam_model,'CheckpointLoaderSimple')?.ckpt_name,prompt:conditioning.prompt,threshold:p.detection_threshold,maxObjects:p.max_objects,detectInterval:p.detect_interval,
   ...(num(p.scene_threshold)?{sceneThreshold:p.scene_threshold}:{}),denoise:num(p.strength)||split?.denoise,cropFactor:p.crop_factor,feather:p.feather,
   ...(p.min_face!==undefined?{minFace:p.min_face}:{}),...(p.subjects!==undefined?{subjects:p.subjects}:{})};
  if(isFaceRefineBlock(block))stages.faceRefine=block;else skipped.push('faceRefine');
 }else if(h3&&!skipped.includes('faceRefine'))stages.faceRefine=null;
 stages.videoPost=postStages();
 return {stages:Object.fromEntries(Object.entries(stages).filter(([,v])=>v!==undefined)) as VideoStages,skipped};

 function postStages():VideoPost|null|undefined {
  const before=skipped.length,post:Record<string,unknown>={};
  const prepare=stage('videoPost.derope','DaSiWaH3DeropePrepare');
  if(prepare){const d=derope(prepare.key,prepare.inputs);if(d)post.derope=d;else skipped.push('videoPost.derope');}
  const loop=stage('videoPost.loop','DaSiWa_SeamlessLoop')?.inputs;
  if(loop)post.loop={backend:loop.interpolation_backend==='RIFE / FILM'?'rife':'rtx',...(loop.interpolation_backend==='RIFE / FILM'?{model:loop.model_name}:{}),audio:loop.audio_loop==='Beat-aware'?'beat':'crossfade'};
  // The streamed saver runs the upscale and RIFE itself, from the same loaders.
  const stream=stage('videoPost','DEAS_VideoPostStreamSave')?.inputs;
  const scaler=stream?.upscale_model??stage('videoPost.upscaleModel','ImageUpscaleWithModel')?.inputs.upscale_model;
  if(scaler!==undefined)post.upscaleModel=linked(scaler,'UpscaleModelLoader')?.model_name??null;
  const relay=stage('videoPost.relayVsr','VSRDecode')?.inputs;
  if(relay||stream?.relay_model!==undefined){
   skipped.push('videoPost.relayVsr');
   stages.relayVsr=relay?relayOf(relay):relayFiles(stream?.relay_model,stream?.relay_vae,stream?.relay_detail,stream?.relay_memory_saver!==false);
  }
  const rtx=stage('videoPost.rtx','DaSiWa_RTX_UpscalerRefiner')?.inputs;
  if(rtx){
   post.rtx={...(rtx.denoise===true?{denoise:rtx.denoise_quality}:{}),...(rtx.deblur===true?{deblur:rtx.deblur_quality}:{}),...(rtx.upscale!=='Off'?{upscale:{mode:rtx.upscale,quality:rtx.upscale_quality,scale:rtx.scale}}:{}),...(rtx.chunking===true?{chunkFrames:rtx.chunk_frames}:{})};
   if(rtx.disk_output==='auto'||rtx.use_mmap===true)post.diskOutput='auto';
  }
  const rife=stage('videoPost.frameGeneration','FrameInterpolate','DaSiWa_RTX_FrameGeneration');
  if(rife)post.frameGeneration=rife.type==='FrameInterpolate'?{engine:'rife',multiplier:rife.inputs.multiplier,model:linked(rife.inputs.interp_model,'FrameInterpolationModelLoader')?.model_name}:{engine:'rtx',multiplier:rife.inputs.multiplier,mode:rife.inputs.mode};
  else if(stream?.interp_model!==undefined)post.frameGeneration={engine:'rife',multiplier:stream.multiplier,model:linked(stream.interp_model,'FrameInterpolationModelLoader')?.model_name};
  if(!Object.keys(post).length)return ours&&skipped.length===before?null:undefined;
  if(isVideoPost(post))return post;
  skipped.push('videoPost');return undefined;
 }
 function relayOf(decode:Inputs):RelayFiles|undefined {
  // Loader → [memory saver] → one-step sampler → decoder, as `jobs_video_post.rs::relay_vsr` emits it.
  const sampled=linked(decode.samples,'KSampler')?.model,saver=linked(sampled,'DaSiWa_RelayVSRMemorySaver');
  return relayFiles(saver?.model??sampled,decode.vae,decode.detail,!!saver);
 }
 function relayFiles(loader:unknown,decoder:unknown,detail:unknown,memorySaver:boolean):RelayFiles|undefined {
  const files={model:linked(loader,'UNETLoader')?.unet_name,vae:linked(decoder,'VAELoader')?.vae_name,...(detail===1?{}:{detail}),...(memorySaver?{}:{memorySaver})};
  return isVideoPost({relayVsr:{scale:2,...files}})?files as RelayFiles:undefined;
 }
 function derope(key:string,p:Inputs):DeropeBlock|undefined {
  // Prepare (preset) → a second sampler on its latent (strength, LoRA) → Recover (background).
  const passes=Object.values(graph).filter(n=>(n as Node)?.class_type==='SamplerCustomAdvanced'&&at(inputs(n as Node).latent_image)?.[0]===key) as Node[];
  const recovers=Object.values(graph).filter(n=>(n as Node)?.class_type==='DaSiWaH3DeropeRecover'&&at(inputs(n as Node).hold_map)?.[0]===key) as Node[];
  if(passes.length!==1||recovers.length!==1)return undefined;
  const split=linked(inputs(passes[0]).sigmas,'SplitSigmasDenoise'),schedule=linked(split?.sigmas,'BasicScheduler');
  if(!split||!schedule)return undefined;
  let model=schedule.model;const hold=linked(model,'MAIDialHoldMap');if(hold)model=hold.model;
  // A LoRA of the pass itself sits in front of the generation's shifted model. Without one, 6 steps on beta is the distilled chain —
  // which is also what a turbo LoRA the generation already carries comes down to.
  const lora=at(linked(model,'LoraLoaderModelOnly')?.model)?.[1].class_type==='MiniMaxH3SigmaShift'?str(linked(model,'LoraLoaderModelOnly')?.lora_name):undefined;
  const block={preset:p.preset,inject:split.denoise,...(inputs(recovers[0]).keep_background===true?{keepBackground:true}:{}),...(lora?{lora}:schedule.steps===6&&schedule.scheduler==='beta'?{distilled:true}:{})};
  return isVideoPost({derope:block})?block as DeropeBlock:undefined;
 }
}
