import { invoke } from '@tauri-apps/api/core';
import { isMultiPassBlock, type MultiPassBlock } from './multiPass.ts';
import { isLyingSigma } from './lyingSigma.ts';
import { isWildcardRules, type WildcardRules } from './wildcard.ts';
import { DIAL_SECONDS, isDialRows, type DialRow } from './dials.ts';
import { videoStages, type VideoStages } from './videoMetadata.ts';
import { isRegionRow, REGION_ROWS, type RegionRow } from './regions.ts';

export type ImageMetadata = [string,string][];
/** Both sides bound untrusted embedded text; only the selected image is read, never thumbnails. */
export async function readImageMetadata(path:string):Promise<ImageMetadata> {
 const value=await invoke<unknown>('native_media_metadata',{path});
 if(!Array.isArray(value)||value.length>64||!value.every(row=>Array.isArray(row)&&row.length===2&&row.every(v=>typeof v==='string'))
  ||value.reduce((n,row)=>n+row[0].length+row[1].length,0)>2*1024*1024)throw new Error('Invalid image metadata');
 return value as ImageMetadata;
}
const object=(v:unknown):v is Record<string,unknown>=>!!v&&typeof v==='object'&&!Array.isArray(v);
const text=(v:unknown)=>typeof v==='string'?v:JSON.stringify(v,null,2);
/** Legacy Python savers emitted bare NaN cache tokens. Never alter quoted prompt text or evaluate input. */
export function parseMetadataJson(value:string):unknown {
 if(value.length>2*1024*1024)throw new Error('Metadata too large');
 try{return JSON.parse(value);}catch{
  let quoted=false,escaped=false,out='';
  for(let i=0;i<value.length;i++){
   const c=value[i];
   if(!quoted&&value.startsWith('NaN',i)&&/[\s[:,]/.test(value[i-1]??'')&&/[\s,\]}]/.test(value[i+3]??'')){
    out+='null';i+=2;continue;
   }
   out+=c;
   if(escaped){escaped=false;continue;}
   if(quoted&&c==='\\'){escaped=true;continue;}
   if(c==='"')quoted=!quoted;
  }
  return JSON.parse(out);
 }
}
/** Recognize Swarm's JSON envelope and ComfyUI API graphs; preserve unfamiliar metadata as text. */
export function imageMetadataRows(entries:ImageMetadata):ImageMetadata {
 const rows:ImageMetadata=[];
 const hasPrompt=entries.some(([key])=>key.toLowerCase()==='prompt');
 // A run-time prompt (wildcards) is no graph literal; only the saver's A1111 text holds what was executed.
 const executed=generationSettings(entries.filter(([key])=>key.toLowerCase()==='parameters'));
 for(const [key,value] of entries){
  if(key.toLowerCase()==='workflow'&&hasPrompt)continue; // The API graph already contains the execution settings, not editor coordinates.
  let parsed:unknown;try{parsed=parseMetadataJson(value);}catch{rows.push([key,value]);continue;}
  if(object(parsed)&&object(parsed.sui_image_params)){
   for(const section of ['sui_image_params','sui_extra_data']){
    const data=parsed[section];if(object(data))for(const [name,v] of Object.entries(data))rows.push([name,text(v)]);
   }
  }else if(key.toLowerCase()==='prompt'&&object(parsed)){
   const settings=comfy(parsed);
   if(settings?.media==='video'){
    const names:Record<string,string>={positive:'prompt',negative:'negative_prompt',checkpoint:'model',cfg:'cfgscale',frameRate:'fps'};
    for(const [name,v] of Object.entries(settings)){
     if(v===undefined||['media','skipped'].includes(name))continue;
     if(name==='video'){for(const [stage,value] of Object.entries(v as VideoStages))if(value!==null)rows.push([stage,text(value)]);continue;}
     rows.push([names[name]??name,name==='loras'&&Array.isArray(v)?v.map(l=>`${l.name} (${l.strength})`).join(', '):text(v)]);
    }
    continue;
   }
   const fields:ImageMetadata=[];
   if(executed?.positive&&settings?.positive===undefined)rows.push(['prompt',executed.positive],...(executed.negative!==undefined?[['negative_prompt',executed.negative]] as ImageMetadata:[]));
   for(const [id,node] of Object.entries(parsed))if(object(node)&&typeof node.class_type==='string'&&object(node.inputs)){
    for(const [name,v] of Object.entries(node.inputs)){
     // Linked outputs are graph wiring, not the value of the setting.
     if(Array.isArray(v)&&v.length===2&&typeof v[0]==='string'&&Number.isInteger(v[1]))continue;
     fields.push([`${node.class_type} #${id} · ${name}`,text(v)]);
    }
   }
   rows.push(...(fields.length&&fields.length<=512?fields:[[key,value]] as ImageMetadata));
  }else rows.push([key,value]);
 }
 return rows;
}

/** Settings an image's metadata can put back into the generation controls; absent keys were not found. */
export interface GenerationSettings {
 lyingSigma?:import('./lyingSigma').LyingSigmaSettings;
 skipLayers?:string;
 wildcard?:WildcardRules;
 /** Partial video graph settings are not an executable/restorable DEAS video intent. */
 media?:'video';frames?:number;frameRate?:number;sigmas?:number[];
 /** What the graph's own wiring says about the other video settings and the stages after sampling. */
 video?:VideoStages;
 positive?:string;negative?:string;checkpoint?:string;seed?:number;steps?:number;cfg?:number;sampler?:string;scheduler?:string;width?:number;height?:number;/** The saved size when the savers cut the rendered picture to it. */ exactSize?:{width:number;height:number};
 loras?:{name:string;strength:number}[];
 /** Split-loader components read from the literal CLIP/VAE loaders feeding the sampler. */
 textEncoder?:string;textEncoder2?:string;vae?:string;
 /** MiniMax H3 Dial Rack rows as the `MAIDialRack` node ran them; `[]` = an H3 graph that ran none. */
 dials?:DialRow[];
 /** Set with `dials` when their time curves came from a continued H3 segment: the piece second its window starts at. The curves are in piece seconds. */
 dialStart?:number;
 /** Samplers that ran again straight on the first one's latent; without `sigmas`, which follow from the schedule. */
 multiPass?:MultiPassBlock;
 /** Regional prompt boxes the graph joined to the main prompt. */
 regions?:RegionRow[];
 /** Image-to-image source wiring: the uploaded input name, the sampler denoise and a model upscale before the exact resize. */
 inputImage?:string;denoise?:number;upscaleModel?:string;
 /** Values found but not translatable to ComfyUI (`Sampler: PLMS`), shown to the user instead of applied. */
 skipped?:string[];
}
// A1111 display names → ComfyUI sampler ids (Civitai's samplerMap plus the newer schedulers A1111 writes as suffixes).
const samplerNames=new Map<string,string>([['euler a','euler_ancestral'],['euler','euler'],['lms','lms'],['heun','heun'],['dpm2','dpm_2'],['dpm2 a','dpm_2_ancestral'],['dpm++ 2s a','dpmpp_2s_ancestral'],['dpm++ 2m','dpmpp_2m'],['dpm++ sde','dpmpp_sde'],['dpm++ 2m sde','dpmpp_2m_sde'],['dpm++ 2m sde heun','dpmpp_2m_sde_heun'],['dpm++ 3m sde','dpmpp_3m_sde'],['dpm fast','dpm_fast'],['dpm adaptive','dpm_adaptive'],['ddim','ddim'],['ddpm','ddpm'],['uni_pc','uni_pc'],['unipc','uni_pc'],['lcm','lcm']]);
const schedulerNames=new Map<string,string>([['karras','karras'],['exponential','exponential'],['sgm uniform','sgm_uniform'],['simple','simple'],['normal','normal'],['beta','beta'],['ddim','ddim_uniform'],['ddim uniform','ddim_uniform'],['uniform','simple'],['automatic','normal'],['kl optimal','kl_optimal'],['linear quadratic','linear_quadratic']]);
/** A1111 `Sampler: DPM++ 2M Karras` → ComfyUI sampler + scheduler; already-ComfyUI ids pass through; unknown → null. */
export function comfySampler(name:string):{sampler:string;scheduler?:string}|null {
 const words=name.trim().toLowerCase().split(/\s+/);
 // A bare ComfyUI id passes through (`dpmpp_3m_sde_gpu`, `deis`); an A1111-only name like `PLMS` must not.
 if(words.length===1&&/^[a-z0-9_]+$/.test(words[0])&&!samplerNames.has(words[0])&&(words[0].includes('_')||[...samplerNames.values(),'deis','ipndm'].includes(words[0])))return {sampler:words[0]};
 for(let cut=words.length;cut>0;cut--){
  const sampler=samplerNames.get(words.slice(0,cut).join(' '));if(!sampler)continue;
  const rest=words.slice(cut).join(' ');if(!rest)return {sampler};
  const scheduler=schedulerNames.get(rest)??(/^[a-z0-9]+_[a-z0-9_]+$/.test(rest)?rest:undefined);
  return scheduler?{sampler,scheduler}:null;
 }
 return null;
}
const num=(v:unknown)=>{const n=typeof v==='string'?(v.trim()?Number(v):NaN):v;return typeof n==='number'&&Number.isFinite(n)?n:undefined;};
const str=(v:unknown)=>typeof v==='string'&&v.trim()?v:undefined;
/** `<lora:name:weight>` tags as A1111 and the DaSiWa saver write them; the prompt keeps its words only. */
function loraTags(prompt:string){
 const loras:{name:string;strength:number}[]=[];
 const text=prompt.replace(/<lora:([^>]+)>/gi,(_,body:string)=>{const parts=body.split(':');const strength=parts.length>1?num(parts[parts.length-1]):undefined;loras.push({name:(strength===undefined?parts:parts.slice(0,-1)).join(':').trim(),strength:strength??1});return '';}).replace(/\s*,\s*(,\s*)+/g,', ').replace(/^[\s,]+|[\s,]+$/g,'');
 return {text,loras};
}
/** A1111 `parameters` text: prompt lines, `Negative prompt:` lines, then one `Key: value, Key: "quoted, value"` line. */
function a1111(text:string):GenerationSettings|null {
 const lines=text.split('\n');const at=lines.findIndex(l=>/^Steps: ?\d/.test(l));if(at<0)return null;
 const fields:Record<string,string>={};
 for(const m of lines[at].matchAll(/([A-Za-z][^:,]*): ("(?:[^"\\]|\\.)*"|[^,]*)/g))fields[m[1].trim()]=m[2].startsWith('"')?m[2].slice(1,-1).replace(/\\(.)/g,'$1'):m[2].trim();
 const [positive,...negative]=lines.slice(0,at).join('\n').split('Negative prompt:');
 const {text:prompt,loras}=loraTags(positive.trim());
 const skipped:string[]=[];
 const mapped=fields.Sampler?comfySampler(fields.Sampler):null;if(fields.Sampler&&!mapped)skipped.push(`Sampler: ${fields.Sampler}`);
 const schedule=fields['Schedule type']?schedulerNames.get(fields['Schedule type'].toLowerCase()):undefined;if(fields['Schedule type']&&!schedule)skipped.push(`Schedule type: ${fields['Schedule type']}`);
 const [width,height]=(fields.Size??'').split('x').map(num);
 return {positive:prompt,negative:negative.length?negative.join('Negative prompt:').trim():undefined,checkpoint:str(fields.Model),seed:num(fields.Seed),steps:num(fields.Steps),cfg:num(fields['CFG scale']),sampler:mapped?.sampler,scheduler:schedule??mapped?.scheduler,width,height,loras:loras.length?loras:undefined,skipped:skipped.length?skipped:undefined};
}
/** Read literal inputs along known compiler wiring; never evaluate a graph or infer a full DEAS intent. */
function comfy(graph:Record<string,unknown>):GenerationSettings|null {
 const nodes=Object.values(graph).filter(object);
 const node=(v:unknown)=>Array.isArray(v)&&v.length===2&&typeof v[0]==='string'&&Number.isInteger(v[1])&&v[1]>=0&&Object.hasOwn(graph,v[0])?graph[v[0]]:undefined;
 const inputs=(n:unknown):Record<string,unknown>=>object(n)&&object(n.inputs)?n.inputs:{};
 const kind=(n:unknown)=>object(n)?n.class_type:undefined;
 const samplerEntry=Object.entries(graph).find(([,n])=>object(n)&&['KSampler','KSamplerAdvanced','SamplerCustomAdvanced'].includes(String(n.class_type)));if(!samplerEntry)return null;
 const [samplerKey,sampler]=samplerEntry as [string,Record<string,unknown>];
 const i=inputs(sampler),custom=sampler.class_type==='SamplerCustomAdvanced';
 const guider=node(i.guider),g=inputs(guider),schedule=node(i.sigmas),z=inputs(schedule);
 let samplerNode=node(i.sampler),lyingSigma:import('./lyingSigma').LyingSigmaSettings|undefined;
 const lyingSigmaSkipped:string[]=[];
 if(custom&&(kind(samplerNode)==='DEAS_LyingSigmaSampler'||kind(samplerNode)==='LyingSigmaSampler')){
  const p=inputs(samplerNode),inner=node(p.sampler);
  const candidate={factor:p.dishonesty_factor,startPercent:p.start_percent,endPercent:p.end_percent};
  if(Array.isArray(i.sampler)&&i.sampler[1]===0&&Array.isArray(p.sampler)&&p.sampler[1]===0&&kind(inner)==='KSamplerSelect'&&isLyingSigma(candidate))lyingSigma=candidate;
  else lyingSigmaSkipped.push('lyingSigma');
  samplerNode=inner;
 }
 // A music video's song sits between the Director and the sampler (`jobs_video.rs::anchor_soundtrack`).
 const conditioned=custom?g.positive??g.conditioning:i.positive,joined=kind(node(conditioned))==='MiniMaxH3AddGuide'?inputs(node(conditioned)).positive:conditioned,negative=custom?g.negative:i.negative;
 // Regional prompting (jobs.rs::compile): boxes and masks joined to the untouched main prompt, the last region outermost.
 const {base:positive,regions,skipped:regionSkipped}=regionsOf(joined);
 function regionsOf(link:unknown):{base:unknown;regions?:RegionRow[];skipped:string[]} {
  const invoke=node(link);
  // The node pack's own regional nodes take masks only; their main prompt is an input.
  if(String(kind(invoke)).startsWith('DaSiWaRegional'))return {base:inputs(invoke).conditioning,skipped:['regions']};
  const found:Record<string,unknown>[]=[];let base=link;
  for(let depth=0;depth<REGION_ROWS&&kind(node(base))==='ConditioningCombine';depth++){
   const p=inputs(node(base)),set=node(p.conditioning_2);
   if(!['ConditioningSetAreaPercentage','ConditioningSetAreaPercentageVideo','ConditioningSetMask'].includes(String(kind(set)))||kind(node(inputs(set).conditioning))!=='CLIPTextEncode')return {base:link,skipped:[]};
   found.unshift(set as Record<string,unknown>);base=p.conditioning_1;
  }
  if(!found.length)return {base:link,skipped:[]};
  const rows=found.flatMap(set=>{
   const p=inputs(set),r4=(v:number)=>Math.round(v*1e4)/1e4;
   let area:Record<string,unknown>|undefined=p;
   if(kind(set)==='ConditioningSetMask'){
    // A box drawn as a mask (Krea 2 and Anima, 0.4.32 and 0.4.33): a white rectangle placed on a black canvas. A painted mask is a file and has no box.
    const m=node(p.mask),c=inputs(m),canvas=inputs(node(c.destination)),box=inputs(node(c.source));
    const [w,h]=[num(canvas.width),num(canvas.height)];
    area=kind(m)==='MaskComposite'&&w&&h?{x:r4(Number(c.x)/w),y:r4(Number(c.y)/h),width:r4(Number(box.width)/w),height:r4(Number(box.height)/h)}:undefined;
   }
   const row={on:true,prompt:inputs(node(p.conditioning)).text,weight:p.strength,x:area?.x,y:area?.y,width:area?.width,height:area?.height};
   // Rounded pixels can end a hair over the edge.
   if(typeof row.x==='number'&&typeof row.width==='number'&&row.x+row.width>1)row.width=r4(1-row.x);
   if(typeof row.y==='number'&&typeof row.height==='number'&&row.y+row.height>1)row.height=r4(1-row.y);
   return isRegionRow(row)?[row]:[];
  });
  return {base,regions:rows,skipped:rows.length<found.length?['regions']:[]};
 }
 const textOf=(link:unknown,depth=0):string|undefined=>{
  if(depth>=64)return undefined;
  const n=node(link),p=inputs(n),type=kind(n),port=Array.isArray(link)?link[1]:0;
  if(type==='CLIPTextEncode')return port===0&&typeof p.text==='string'?p.text:undefined;
  if(['TextEncodeQwenImage21','DEAS_ImagePromptEncode','TextEncodeMageFlowEdit'].includes(String(type)))return (port===0||port===1)&&typeof p[port===1?'negative_prompt':'prompt']==='string'?p[port===1?'negative_prompt':'prompt'] as string:undefined;
  if(['LTXVConditioning','LTXVAddGuide','WanImageToVideo','WanFirstLastFrameToVideo'].includes(String(type)))return port===0||port===1?textOf(p[port===1?'negative':'positive'],depth+1):undefined;
  if(type==='unCLIPConditioning')return textOf(p.conditioning,depth+1);
  if(type==='MiniMaxH3DirectorGuide'){
   const d=node(p.guide);return kind(d)==='MiniMaxH3Director'&&typeof inputs(d).prompt==='string'?inputs(d).prompt as string:undefined;
  }
  // ZeroOut and wildcard outputs are computed, not the original/realized prompt strings.
  return undefined;
 };
 let checkpoint:string|undefined,skipLayers:string|undefined,dials:DialRow[]|undefined;
 const dialSkipped:string[]=[];
 const slgSkipped:string[]=[];let slgSeen=false;
 const loras:NonNullable<GenerationSettings['loras']>=[];let completeLoras=true;
 let model=custom?g.model:i.model;
 const seen=new Set<unknown>();
 for(let depth=0;depth<64;depth++){
  const n=node(model),p=inputs(n),type=kind(n);if(!n)break;
  if(seen.has(n)){loras.length=0;break;}seen.add(n);
  if(['CheckpointLoaderSimple','UNETLoader','UnetLoaderGGUF'].includes(String(type))){checkpoint=str(p.ckpt_name??p.unet_name);break;}
  if(type==='SkipLayerGuidanceDiTSimple'){
   // DEAS can represent only one full-schedule, single-block uncond SLG patch.
   if(!slgSeen&&Array.isArray(model)&&model[1]===0&&p.double_layers===''&&p.start_percent===0&&p.end_percent===1&&typeof p.single_layers==='string'&&(p.single_layers===''||/^\s*\d+(?:\s*,\s*\d+)*\s*$/.test(p.single_layers)))skipLayers=p.single_layers;
   else {skipLayers=undefined;slgSkipped.push('skipLayers');}
   slgSeen=true;
  }
  if(type==='MAIDialRack'&&!dials){
   let rows:unknown;try{rows=typeof p.rack==='string'?JSON.parse(p.rack):undefined;}catch{rows=undefined;}
   if(isDialRows(rows))dials=rows.map(r=>({...r}));else dialSkipped.push('dials');
  }
  if(type==='LoraLoader'||type==='LoraLoaderModelOnly'){
   const name=str(p.lora_name),strength=num(p.strength_model);
   if(name&&strength!==undefined)loras.unshift({name,strength});else completeLoras=false;
  }
  model=type==='MiniMaxH3Director'?p.ref2va_model??p.fl2va_model:p.model;
 }
 // Components: the positive encoder's CLIP through LoRA clip outputs, and the VAE decoding this sampler's latent.
 let textEncoder:string|undefined,textEncoder2:string|undefined,vae:string|undefined;
 const sampled=custom?g.model:i.model;
 let clip=inputs(node(positive)).clip;
 for(let depth=0;depth<64;depth++){
  const n=node(clip),p=inputs(n),type=String(kind(n));if(!n)break;
  if(type==='LoraLoader'&&Array.isArray(clip)&&clip[1]===1){clip=p.clip;continue;}
  if(type==='CLIPLoader'||type==='CLIPLoaderGGUF')textEncoder=str(p.clip_name);
  if(type==='DualCLIPLoader'||type==='DualCLIPLoaderGGUF'){textEncoder=str(p.clip_name1);textEncoder2=str(p.clip_name2);}
  break;
 }
 const decode=nodes.find(n=>['VAEDecode','VAEDecodeTiled'].includes(String(n.class_type))&&Array.isArray(inputs(n).samples)&&(inputs(n).samples as unknown[])[0]===samplerKey);
 // H3 decodes behind its segment nodes; the Director Guide names the same VAE.
 const vaeNode=node(inputs(decode).vae??(kind(node(positive))==='MiniMaxH3DirectorGuide'?inputs(node(positive)).vae:undefined));if(kind(vaeNode)==='VAELoader')vae=str(inputs(vaeNode).vae_name);
 // DEAS image-to-image: LoadImage → [ImageUpscaleWithModel] → [ImageScale] → VAEEncode(Tiled) → sampler.
 let inputImage:string|undefined,upscaleModel:string|undefined,resized:Record<string,unknown>|undefined;
 if(!custom&&['VAEEncode','VAEEncodeTiled'].includes(String(kind(node(i.latent_image))))){
  let pixels=inputs(node(i.latent_image)).pixels;
  for(let depth=0;depth<8;depth++){
   const n=node(pixels),p=inputs(n),type=kind(n);if(!n)break;
   if(type==='ImageScale'&&!resized){resized=p;pixels=p.image;continue;}
   if(type==='ImageUpscaleWithModel'&&!upscaleModel){const loader=node(p.upscale_model);upscaleModel=kind(loader)==='UpscaleModelLoader'?str(inputs(loader).model_name):undefined;if(!upscaleModel)break;pixels=p.image;continue;}
   if(type==='LoadImage')inputImage=str(p.image);
   break;
  }
  if(!inputImage){upscaleModel=undefined;resized=undefined;}
 }
 let latent=inputs(node(i.latent_image));
 let latentKind=kind(node(i.latent_image));
 for(let depth=0;depth<64;depth++){
  const next=latentKind==='LTXVConcatAVLatent'?latent.video_latent:latentKind==='LTXVAddGuide'?latent.latent:undefined;
  if(!next)break;latentKind=kind(node(next));latent=inputs(node(next));
 }
 const conditioning=inputs(node(positive)),directorNode=node(conditioning.guide),director=inputs(directorNode);
 const video=['EmptyLTXVLatentVideo','WanImageToVideo','WanFirstLastFrameToVideo'].includes(String(latentKind))||kind(directorNode)==='MiniMaxH3Director';
 // DEAS hands the Director the exact length of a new take (17k+5 frames); any other duration is snapped by the node and stays open.
 const directed=Math.round(Number(director.duration)*24);
 const frameRate=video?num(conditioning.frame_rate??director.frame_rate):undefined;
 let sigmas:number[]|undefined;
 if(kind(schedule)==='ManualSigmas'&&typeof z.sigmas==='string'){
  const values=z.sigmas.split(',').map(num);
  if(values.length>=2&&values.every((v):v is number=>v!==undefined&&v>=0)&&values.at(-1)===0&&values.every((v,n)=>n===0||values[n-1]!>v))sigmas=values;
 }
 const multiPass=followUps();
 /** DEAS's follow-up passes: samplers chained latent to latent. Wan's low-noise half adds no noise and is no pass of its own. */
 function followUps():MultiPassBlock|undefined {
  let key=samplerKey,first:Record<string,unknown>|undefined,passes=1;
  for(const seenKeys=new Set([key]);;){
   const next=Object.entries(graph).find(([k,n])=>!seenKeys.has(k)&&['KSampler','KSamplerAdvanced','SamplerCustomAdvanced'].includes(String(kind(n)))&&Array.isArray(inputs(n).latent_image)&&(inputs(n).latent_image as unknown[])[0]===key);
   if(!next)break;key=next[0];seenKeys.add(key);
   if(inputs(next[1]).add_noise==='disable')continue;
   passes++;first??=next[1] as Record<string,unknown>;
  }
  if(!first)return undefined;
  // `share` keeps floor(steps / denoise) at the total the graph shows.
  const p=inputs(first),share=(n:number,of:number)=>Math.floor(n*1000/of)/1000;
  let steps:number|undefined,denoise:number|undefined;
  if(kind(first)==='KSampler'){steps=num(p.steps);denoise=num(p.denoise);}
  else if(kind(first)==='KSamplerAdvanced'){const total=num(p.steps),start=num(p.start_at_step);if(total&&start!==undefined){steps=total-start;denoise=share(steps,total);}}
  else{
   const tail=node(p.sigmas),q=inputs(tail);
   if(kind(tail)==='BasicScheduler'){steps=num(q.steps);denoise=num(q.denoise);}
   else{
    const total=kind(tail)==='ManualSigmas'?(sigmas?.length??0)-1:num(inputs(node(q.sigmas)).steps);
    steps=kind(tail)==='ManualSigmas'?String(q.sigmas).split(',').length-1:kind(tail)==='SplitSigmas'&&total?total-(num(q.step)??total):undefined;
    if(steps&&total&&total>0)denoise=share(steps,total);
   }
  }
  const block={passes,steps,denoise};
  return isMultiPassBlock(block,false)?block:undefined;
 }
 if(slgSeen&&!checkpoint)slgSkipped.push('skipLayers');
 // A continued H3 segment's curves run in the clip's own seconds, moved by its window start. DEAS writes that start (a piece frame) beside
 // the source, so they come back as authored; a file from before has no start and its curves are not restorable.
 let continued=false,windowStart:unknown,dialStart:number|undefined;
 try{const c=JSON.parse(String(director.timeline_data??'{}'))?.continuity;continued=typeof c?.source_id==='string'&&c.source_id!=='';windowStart=c?.deas_dial_window_start;}catch{/* no timeline */}
 if(dials&&continued&&dials.some(r=>r.time)){
  const start=Number.isSafeInteger(windowStart)&&(windowStart as number)>=0&&(windowStart as number)/24<=DIAL_SECONDS?(windowStart as number)/24:undefined;
  const authored=start===undefined?undefined:dials.map(r=>r.time?{...r,time:{...r.time,points:r.time.points.map(([t,level])=>[Math.round((t+start)*1e4)/1e4,level] as const)}}:r);
  if(isDialRows(authored)){dials=authored;dialStart=start;}
  else{dials=undefined;dialSkipped.push('dials.time');}
 }
 const h3Frames=kind(directorNode)==='MiniMaxH3Director'&&!continued&&director.frame_rate===24&&Math.abs(Number(director.duration)*24-directed)<1e-6&&directed>=5&&(directed-5)%17===0?directed:undefined;
 const {stages,skipped:stageSkipped}=video?videoStages(graph,samplerKey,sampled,conditioning):{stages:undefined,skipped:[]};
 if(!dials&&!dialSkipped.length&&kind(directorNode)==='MiniMaxH3Director')dials=[];
 // Wildcard rules restore only from the wired node's literal inputs: a wildcard
 // node whose output feeds the prompt chain is the setting itself, an unwired or
 // doubled one is not evidence of anything (D-09: never invent intent).
 let wildcard:WildcardRules|undefined;
 const wildcardSkipped:string[]=[];
 const wildcards=nodes.filter(n=>String(n.class_type)==='DaSiWa_WildcardPresetPromptBuilder');
 if(wildcards.length>1)wildcardSkipped.push('wildcard');
 else if(wildcards.length===1){
  const wp=wildcards[0];
  const correlated=[positive,negative].some(link=>{
   const enc=node(Array.isArray(link)?link:undefined);
   const text=inputs(enc).text;
   return Array.isArray(text)&&node(text)===wp;
  });
  if(!correlated)wildcardSkipped.push('wildcard');
  else{
   const p=inputs(wp);
   let selection:unknown;
   try{selection=typeof p.selection_state==='string'?JSON.parse(p.selection_state):undefined;}catch{selection=undefined;}
   const candidate={style:str(p.style),seed:num(p.seed),reroll:num(p.reroll),token_budget:num(p.token_budget),auto_reroll:typeof p.auto_reroll==='boolean'?p.auto_reroll:undefined,selection_state:selection,variables_json:str(p.variables_json),variable_selections:str(p.variable_selections)};
   if(isWildcardRules(candidate))wildcard=candidate;else wildcardSkipped.push('wildcard');
  }
 }
 const cut=nodes.map(n=>/^(\d+)x(\d+)@\d+x\d+$/.exec(String(inputs(n).exact_size??''))).find(Boolean),exactSize=cut?{width:Number(cut[1]),height:Number(cut[2])}:undefined;
 const skipped=[...lyingSigmaSkipped,...slgSkipped,...dialSkipped,...regionSkipped,...wildcardSkipped,...stageSkipped];
 return {positive:textOf(positive),negative:textOf(negative),checkpoint,skipLayers:checkpoint?skipLayers:undefined,
  seed:num(custom?inputs(node(i.noise)).noise_seed:i.seed??i.noise_seed),
  steps:custom?(sigmas?sigmas.length-1:['BasicScheduler','Flux2Scheduler'].includes(String(kind(schedule)))?num(z.steps):undefined):num(i.steps),
  cfg:custom?(kind(guider)==='CFGGuider'?num(g.cfg):undefined):num(i.cfg),
  sampler:str(custom?inputs(samplerNode).sampler_name:i.sampler_name),scheduler:str(custom?kind(schedule)==='BasicScheduler'?z.scheduler:undefined:i.scheduler),sigmas,lyingSigma,multiPass,
  width:num(resized?.width??latent.width??director.width),height:num(resized?.height??latent.height??director.height),...(exactSize?{exactSize}:{}),loras:checkpoint&&completeLoras?loras:undefined,
  textEncoder,textEncoder2,vae,dials,dialStart,regions,wildcard,inputImage,denoise:inputImage?num(i.denoise):undefined,upscaleModel,
  ...(video?{media:'video' as const,frames:num(latent.length)??h3Frames,frameRate,...(stages&&Object.keys(stages).length?{video:stages}:{}),skipped:['video.intent',...skipped]}:skipped.length?{skipped}:{}),
 };
}
/** SwarmUI `sui_image_params`. */
function swarm(p:Record<string,unknown>):GenerationSettings {
 const names=typeof p.loras==='string'?p.loras.split(',').map(s=>s.trim()).filter(Boolean):Array.isArray(p.loras)?p.loras.map(String):[];
 const weights=typeof p.loraweights==='string'?p.loraweights.split(','):Array.isArray(p.loraweights)?p.loraweights:[];
 const loras=names.map((name,i)=>({name,strength:num(weights[i])??1}));
 return {positive:typeof p.prompt==='string'?p.prompt:undefined,negative:typeof p.negativeprompt==='string'?p.negativeprompt:undefined,checkpoint:str(p.model),seed:num(p.seed),steps:num(p.steps),cfg:num(p.cfgscale),sampler:str(p.sampler),scheduler:str(p.scheduler),width:num(p.width),height:num(p.height),loras:Object.hasOwn(p,'loras')?loras:undefined};
}
/** Literal Comfy inputs take precedence over lossy display parameters; missing values can come from A1111/Swarm. */
export function generationSettings(entries:ImageMetadata):GenerationSettings|null {
 const clean=(found:GenerationSettings|null):GenerationSettings=>Object.fromEntries(Object.entries(found??{}).filter(([key,v])=>v!==undefined&&(v!==''||key==='positive'||key==='negative')&&!(typeof v==='string'&&/^[a-z_]+_not_found(?:\.safetensors)?$/.test(v))));
 let parameters:GenerationSettings|null=null,graph:GenerationSettings|null=null;
 for(const [key,value] of entries){
  if(!['parameters','usercomment','imagedescription','prompt'].includes(key.toLowerCase()))continue;
  let parsed:unknown;try{parsed=parseMetadataJson(value);}catch{parsed=undefined;}
  if(key.toLowerCase()==='prompt'){if(object(parsed))graph??=comfy(parsed);}
  else parameters??=object(parsed)&&object(parsed.sui_image_params)?swarm(parsed.sui_image_params):a1111(value);
 }
 if(!graph&&!parameters)return null;
 const result:GenerationSettings={...clean(parameters),...clean(graph),skipped:[...(parameters?.skipped??[]),...(graph?.skipped??[])]};
 if(graph?.sampler&&result.skipped)result.skipped=result.skipped.filter(v=>!v.startsWith('Sampler:'));
 if(graph?.scheduler&&result.skipped)result.skipped=result.skipped.filter(v=>!v.startsWith('Schedule type:'));
 if(!result.skipped?.length)delete result.skipped;
 // Explicit sigmas are the schedule; a saver display field must not invent a named scheduler for them.
 if(result.sigmas)delete result.scheduler;
 return result.positive!==undefined||result.negative!==undefined||result.seed!==undefined||result.steps!==undefined?result:null;
}
