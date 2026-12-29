import { isNamingPrefs, type NamingPrefs, type NamingStage } from '../../lib/outputNaming';
import { useI18n } from '../../i18n/I18nProvider';
import { findInLibrary } from '../../lib/wizards';
import type { RecipeAllowlist } from '../../lib/execution';
import { isBoolean, readPref, writePref } from '../../lib/preferences';
import { frameGenModes, rtxQualities, rtxUpscaleModes, type DiskOutputMode, type LoopAudio, type RtxQuality, type VideoPost } from '../../lib/videoIntent';

/** Remembered TVE post-processing controls; `toVideoPost` keeps only enabled stages so untouched intents stay byte-identical. */
export interface TvePref { nameStages?:NamingPrefs; upscaleModel:string; denoise:boolean; denoiseQuality:RtxQuality; deblur:boolean; deblurQuality:RtxQuality; rtxUpscale:boolean; rtxMode:typeof rtxUpscaleModes[number]; rtxQuality:RtxQuality; rtxScale:number; useMmap:boolean; /** RTX output disk tier (Studio offers off/auto; `always` from 0.3.91 means auto); absent in a preference saved before it (then `useMmap` decides). */ diskOutput?:DiskOutputMode; chunkFrames:number; frameGen:boolean; engine:'rtx'|'rife'; multiplier:number; mode:typeof frameGenModes[number]; rifeModel:string; loop:boolean; loopBackend:'rife'|'rtx'; loopModel:string; loopAudio:LoopAudio; relayVsr:boolean; relayScale:number; relayModel:string; relayVae:string; relayDetail:number; /** Low-VRAM chunking for RelayVSR (node pack 0.5.73+); owner-ratified default ON — absent in a preference saved before it means ON. */ relayMemorySaver:boolean }
export const defaultTve:TvePref={upscaleModel:'',denoise:false,denoiseQuality:'Ultra',deblur:false,deblurQuality:'Ultra',rtxUpscale:false,rtxMode:'VSR',rtxQuality:'Ultra',rtxScale:2,useMmap:false,diskOutput:'off',chunkFrames:16,frameGen:false,engine:'rtx',multiplier:2,mode:'HIGH',rifeModel:'',loop:false,loopBackend:'rife',loopModel:'',loopAudio:'crossfade',relayVsr:false,relayScale:2,relayModel:'',relayVae:'',relayDetail:0.75,relayMemorySaver:true};
/** An intent without `detail` runs at the node's own 1, so history keeps its meaning; only the controls start lower (owner, 2026-12-23: less flicker on every 15th frame). */
const relayDetailOf=(p:TvePref)=>p.relayDetail??defaultTve.relayDetail;
const postPreferenceKeys=['studio.run.tve','studio.tve.post'];
const relayDetailMigrated='studio.tve.relayDetailDefault';
/** Every start saves the controls, so the former default 1 sits in each stored preference: replace it once. A 1 set after that stays. */
export function migrateRelayDetailDefault(){
 if(readPref(relayDetailMigrated,false,isBoolean))return;
 for(const key of postPreferenceKeys){const saved=readPref<TvePref|null>(key,null,isTvePref);if(saved?.relayDetail===1)writePref(key,{...saved,relayDetail:defaultTve.relayDetail});}
 writePref(relayDetailMigrated,true);
}
/** Absent fields (a preference saved before the RTX memory controls) keep their defaults. */
export const isTvePref=(v:unknown):v is TvePref=>{const o=v as Record<string,unknown>;return !!o&&typeof o==='object'&&(o.nameStages===undefined||isNamingPrefs(o.nameStages))&&['rtx','rife'].includes(o.engine as string)&&Object.entries(defaultTve).every(([k,d])=>o[k]===undefined||typeof o[k]===typeof d);};
/** Studio's two disk tier choices (#86). The node resolves `always` and the legacy `use_mmap` exactly like `auto`. */
const diskChoices=['off','auto'] as const;
/** Off or Automatic: `always` (0.3.91) and a preference that knew only the `useMmap` boolean both mean Automatic. */
const diskChoice=(d:DiskOutputMode|undefined,mmap:boolean|undefined):typeof diskChoices[number]=>(d===undefined?!!mmap:d!=='off')?'auto':'off';
/** `relayMemorySaverAvailable:false` (an older node pack without DaSiWa_RelayVSRMemorySaver) forces the saver off in the intent even when the preference says ON. */
export function toVideoPost(p:TvePref,opts?:{relayMemorySaverAvailable?:boolean}):VideoPost|undefined{
 const disk=diskChoice(p.diskOutput,p.useMmap);
 const rtx={...(p.denoise?{denoise:p.denoiseQuality}:{}),...(p.deblur?{deblur:p.deblurQuality}:{}),...(p.rtxUpscale?{upscale:{mode:p.rtxMode,quality:p.rtxQuality,scale:p.rtxScale}}:{}),
  // The node's own default is 16; only a changed value reaches the intent.
  ...(p.rtxUpscale&&p.chunkFrames!==undefined&&p.chunkFrames!==16?{chunkFrames:p.chunkFrames}:{})};
 const post:VideoPost={...(p.loop?{loop:p.loopBackend==='rife'?{backend:'rife' as const,model:p.loopModel,audio:p.loopAudio}:{backend:'rtx' as const,audio:p.loopAudio}}:{}),
  ...(p.upscaleModel?{upscaleModel:p.upscaleModel}:{}),
  ...(p.relayVsr?{relayVsr:{scale:p.relayScale===4?4 as const:2 as const,model:p.relayModel,vae:p.relayVae,...(relayDetailOf(p)!==1?{detail:relayDetailOf(p)}:{}),...(p.relayMemorySaver===false||opts?.relayMemorySaverAvailable===false?{memorySaver:false}:{})}}:{}),
  ...(Object.keys(rtx).length?{rtx}:{}),
  // A disk tier only acts where an RTX node runs; native compiles it for older node packs as use_mmap.
  ...(disk==='auto'&&(Object.keys(rtx).length||(p.frameGen&&p.engine==='rtx'))?{diskOutput:disk}:{}),
  ...(p.frameGen?{frameGeneration:p.engine==='rife'?{engine:'rife' as const,multiplier:p.multiplier,model:p.rifeModel}:{engine:'rtx' as const,multiplier:p.multiplier,mode:p.mode}}:{})};
 return Object.keys(post).length?post:undefined;
}
/** Controls from a job's immutable intent (history restore); absent = everything off. */
export function fromVideoPost(v:VideoPost|undefined):TvePref{
 if(!v)return defaultTve;
 const u=v.rtx?.upscale,f=v.frameGeneration,l=v.loop,r=v.relayVsr;
 return {...defaultTve,upscaleModel:v.upscaleModel??'',denoise:!!v.rtx?.denoise,denoiseQuality:v.rtx?.denoise??'Ultra',deblur:!!v.rtx?.deblur,deblurQuality:v.rtx?.deblur??'Ultra',
  rtxUpscale:!!u,rtxMode:u?.mode??'VSR',rtxQuality:u?.quality??'Ultra',rtxScale:u?.scale??2,useMmap:false,diskOutput:diskChoice(v.diskOutput,v.useMmap),chunkFrames:v.rtx?.chunkFrames??16,
  frameGen:!!f,engine:f?.engine??'rtx',multiplier:f?.multiplier??2,mode:f?.engine==='rtx'?f.mode:'HIGH',rifeModel:f?.engine==='rife'?f.model:'',
  loop:!!l,loopBackend:l?.backend??'rife',loopModel:l?.backend==='rife'?l.model:'',loopAudio:l?.audio??'crossfade',
  relayVsr:!!r,relayScale:r?.scale??2,relayModel:r?.model??'',relayVae:r?.vae??'',relayDetail:r?r.detail??1:defaultTve.relayDetail,relayMemorySaver:r?.memorySaver!==false};
}
/** One-line summary of the enabled stages for Run Plan and metadata. */
export function describeVideoPost(v:VideoPost):string{
 return [v.derope&&`De-rope ${v.derope.preset} inject ${v.derope.inject} ${v.derope.lora??(v.derope.distilled?'distilled generation model':'base model')}${v.derope.keepBackground?' · keep static background':''}`,v.loop&&`Seamless loop ${v.loop.backend==='rife'?v.loop.model:'RTX'} ${v.loop.audio==='beat'?'beat-aware':'crossfade'}`,v.upscaleModel,v.relayVsr&&`RelayVSR ×${v.relayVsr.scale} ${v.relayVsr.model} + ${v.relayVsr.vae}${v.relayVsr.detail!==undefined?` detail ${v.relayVsr.detail}`:''}${v.relayVsr.memorySaver===false?' · saver off':''}`,v.rtx?.denoise&&`Denoise ${v.rtx.denoise}`,v.rtx?.deblur&&`Deblur ${v.rtx.deblur}`,v.rtx?.upscale&&`RTX ${v.rtx.upscale.mode} ${v.rtx.upscale.quality} ×${v.rtx.upscale.scale}`,(diskChoice(v.diskOutput,v.useMmap)==='auto'&&'RTX disk auto'),
  v.frameGeneration&&(v.frameGeneration.engine==='rife'?`RIFE ${v.frameGeneration.model} ×${v.frameGeneration.multiplier}`:`RTX FrameGen ${v.frameGeneration.mode} ×${v.frameGeneration.multiplier}`)].filter(Boolean).join(' → ');
}

/** False only when the owned backend was installed for another card than NVIDIA: RTX Video cannot run there, whatever nodes are listed. */
export const rtxHardware=(allow:RecipeAllowlist|null)=>allow?.rtxHardware!==false;
/** Enabled stages that run on RTX Video. */
export const usesRtx=(p:TvePref)=>p.denoise||p.deblur||p.rtxUpscale||(p.frameGen&&p.engine==='rtx')||(p.loop&&p.loopBackend==='rtx');
/** RelayVSR files of one scale from the owned backend's header inventory. */
export const relayFiles=(allow:RecipeAllowlist|null,kind:'models'|'vaes',scale:number)=>(allow?.relayVsr?.[kind]??[]).filter(f=>f.scale===scale).map(f=>f.name);
/** Comfy-Org/RelayVSR release files and their Library catalog entries, per kind and scale. */
export const relayDownloads={models:{entry:'comfy-org-relayvsr-models',target:'diffusion_models',files:{2:'relayvsr_x2_lightx2v_int8_convrot.safetensors',4:'relayvsr_x4_int8_convrot.safetensors'}},
 vaes:{entry:'comfy-org-relayvsr-vae',target:'vae',files:{2:'relayvsr_flash_vae_x2_fp32.safetensors',4:'relayvsr_flash_vae_x4_fp32.safetensors'}}} as const;
export type RelayDownload={kind:'models'|'vaes';scale:2|4;entry:string;target:string;file:string};
/** RelayVSR replaces the model upscale and RTX upscale (one spatial upscaler per chain). */
export const relayConflict=(p:TvePref)=>!!p.relayVsr&&(!!p.upscaleModel||!!p.rtxUpscale);
/** Why an enabled RelayVSR stage cannot run yet (null = ready as far as the frontend can tell). */
/** The TVE tab streams chains without RTX stages or a loop (DEAS_VideoEnhanceStreamSave). */
export const tveStreamed=(p:TvePref)=>!p.denoise&&!p.deblur&&!p.rtxUpscale&&!p.loop&&!(p.frameGen&&p.engine==='rtx');
export function relayIssue(p:TvePref,allow:RecipeAllowlist|null,tveStream=false):'node'|'stream'|'model'|'vae'|'conflict'|null{
 if(!p.relayVsr)return null;
 if(allow&&!['RelayVSRConditioning','VSRDecode','UNETLoader','VAELoader'].every(n=>allow.nodes.includes(n)))return 'node';
 // An older installed stream saver ignores the RelayVSR inputs; the backend restart installs the new one.
 if(tveStream&&allow&&allow.relayVsrStream===false)return 'stream';
 if(relayConflict(p))return 'conflict';
 if(!p.relayModel||(allow&&!allow.diffusionModels?.includes(p.relayModel)))return 'model';
 if(!p.relayVae||(allow&&!allow.vaes?.includes(p.relayVae)))return 'vae';
 return null;
}

/** The TVE post stages (seamless loop → model upscale or RelayVSR → RTX refine → frame generation), each marked as pulled from TVE. */
/** One TVE stage of the controls; the Post-Processing dock gives each its own card, the TVE tab renders all. */
export type TveSection='rtx'|'loop'|'relayVsr'|'frameGen';
export function NameStage({stage,value,onChange,disabled}:{stage:NamingStage;value:TvePref;onChange:(p:TvePref)=>void;disabled?:boolean}){
 const {t}=useI18n();
 return <div className="wb-option"><label className="wb-option-row"><input type="checkbox" data-name-stage={stage} disabled={disabled}
   checked={!!value.nameStages?.[stage]} onChange={e=>onChange({...value,nameStages:{...value.nameStages,[stage]:e.target.checked}})}/>
   {t('studio.run.nameStage')}</label></div>;
}

export function TvePostControls({value,onChange,allow,onRead,disabled=false,fps,modelCard=true,onRelayDownload,section,image=false}:{value:TvePref;onChange:(next:TvePref)=>void;allow:RecipeAllowlist|null;onRead?:()=>void;disabled?:boolean;fps?:number;/** false = the Post dock renders the upscale-model card in its own group. */modelCard?:boolean;/** Opens the host's embedded Library download for a missing RelayVSR file; absent = the Library tab's catalog search. */onRelayDownload?:(download:RelayDownload)=>void;/** Only this stage (no upscale-model card); absent = every stage. */section?:TveSection;/** The IMAGE dock card (RTX stage only): hides the memory-tier block, whose controls (`diskOutput`, `chunkFrames`) are `videoPost` consumers the image arm never sends (W6). Video pages are untouched. */image?:boolean}){
 const {t}=useI18n();
 // Defaults first: a preference saved before a stage existed lacks its fields.
 const set=(patch:Partial<TvePref>)=>onChange({...defaultTve,...value,...patch});
 const rtxCard=rtxHardware(allow);
 const rtxNode=rtxCard&&(!allow||allow.nodes.includes('DaSiWa_RTX_UpscalerRefiner'));
 const frameGenNode=rtxCard&&(!allow||allow.nodes.includes('DaSiWa_RTX_FrameGeneration'));
 const rifeNode=!allow||allow.nodes.includes('FrameInterpolate');
 const loopNode=!allow||allow.nodes.includes('DaSiWa_SeamlessLoop');
 const relayNode=!allow||(allow.nodes.includes('RelayVSRConditioning')&&allow.nodes.includes('VSRDecode'));
 // The memory saver ships with node pack 0.5.73; an older pack simply keeps the native chunking.
 const relayMemorySaverNode=!allow||allow.nodes.includes('DaSiWa_RelayVSRMemorySaver');
 const disk=diskChoice(value.diskOutput,value.useMmap);
 // Enabling or rescaling keeps a still-valid pick, else takes the first header-identified file of that scale.
 const relayPick=(scale:number,keep:TvePref)=>{const models=relayFiles(allow,'models',scale),vaes=relayFiles(allow,'vaes',scale);
  return {relayScale:scale,relayModel:models.includes(keep.relayModel)?keep.relayModel:models[0]??'',relayVae:vaes.includes(keep.relayVae)?keep.relayVae:vaes[0]??''};};
 const relayIssueKey=relayIssue({...defaultTve,...value},allow);
 const modes=allow?.rtxUpscaleModes?.length?rtxUpscaleModes.filter(m=>allow.rtxUpscaleModes!.includes(m)):rtxUpscaleModes;
 const badge=<span className="tve-badge" title={t('studio.tve.post.badgeHint')}>{t('studio.tab.tve')}</span>;
 const quality=(k:'denoiseQuality'|'deblurQuality'|'rtxQuality')=><select data-tve-post={k} disabled={disabled} value={value[k]} onChange={e=>set({[k]:e.target.value as RtxQuality})}>{rtxQualities.map(q=><option key={q} value={q}>{q}</option>)}</select>;
 const rifeModels=allow?.frameInterpolationModels??[];
 const show=(s:TveSection)=>!section||section===s;
 const rtxRefine=value.denoise||value.deblur||value.rtxUpscale,rtxFrames=value.frameGen&&value.engine==='rtx';
 // RTX memory serves every RTX node: alone, it follows the refine stage; with frames only, frame generation.
 // The image card never offers the memory block: its arm sends neither diskOutput nor chunkFrames (W6).
 const memory=!image&&(!section?rtxRefine||rtxFrames:section==='rtx'?rtxRefine:section==='frameGen'&&rtxFrames&&!rtxRefine);
 const rifeSelect=(k:'rifeModel'|'loopModel')=><select data-tve-post={k} aria-label={t('studio.tve.post.engineRife')} disabled={disabled} value={value[k]} onFocus={onRead} onPointerDown={onRead} onChange={e=>set({[k]:e.target.value})}>{!rifeModels.includes(value[k])&&<option value={value[k]}>{value[k]||t('studio.run.latent.choose')}</option>}{rifeModels.filter(m=>k==='rifeModel'||m.toLowerCase().endsWith('.safetensors')).map(m=><option key={m} value={m}>{m}</option>)}</select>;
 return <div className="tve-post" data-tve-post data-tve-section={section}>
  {show('loop')&&<div className="wb-option" data-tve-post="loop"><span><label className="wb-option-row"><input type="checkbox" data-tve-post="loopEnabled" disabled={disabled||!loopNode} checked={!!value.loop} onChange={e=>set({loop:e.target.checked})}/>{t('studio.tve.post.loop')}</label>{badge}</span>
   {!loopNode&&<small>{t('studio.tve.post.loopMissing')}</small>}
   {value.loop&&<>
    <div className="wb-option-row">
     <select data-tve-post="loopBackend" aria-label={t('studio.tve.post.loopBackend')} disabled={disabled} value={value.loopBackend} onChange={e=>set({loopBackend:e.target.value as TvePref['loopBackend']})}><option value="rife">{t('studio.tve.post.engineRife')}</option>{(rtxCard||value.loopBackend==='rtx')&&<option value="rtx" disabled={!frameGenNode}>{t('studio.tve.post.engineRtx')}</option>}</select>
     {value.loopBackend==='rife'&&rifeSelect('loopModel')}
    </div>
    <label className="wb-option-row">{t('studio.tve.post.loopAudio')}<select data-tve-post="loopAudio" disabled={disabled} value={value.loopAudio} onChange={e=>set({loopAudio:e.target.value as LoopAudio})}><option value="crossfade">{t('studio.tve.post.loopCrossfade')}</option><option value="beat">{t('studio.tve.post.loopBeat')}</option></select></label>
    <small>{t('studio.tve.post.loopAudioHint')}</small>
   </>}
   <small>{t('studio.tve.post.loopHint')}</small>
  </div>}
  {show('relayVsr')&&<div className="wb-option" data-tve-post="relayVsr"><span><label className="wb-option-row"><input type="checkbox" data-tve-post="relayVsrEnabled" disabled={disabled||!relayNode} checked={!!value.relayVsr} onFocus={onRead} onPointerDown={onRead}
    onChange={e=>set(e.target.checked?{relayVsr:true,upscaleModel:'',rtxUpscale:false,...relayPick(value.relayScale??2,{...defaultTve,...value})}:{relayVsr:false})}/>{t('studio.tve.post.relayVsr')}</label>{badge}</span>
   {!relayNode&&<small>{t('studio.tve.post.relayVsrMissing')}</small>}
   {value.relayVsr&&<>
    <div className="wb-option-row">
     <select data-tve-post="relayScale" aria-label={t('studio.tve.post.relayScale')} disabled={disabled} value={String(value.relayScale??2)} onChange={e=>set(relayPick(Number(e.target.value),{...defaultTve,...value}))}>{[2,4].map(n=><option key={n} value={String(n)}>{t('studio.tve.post.relayScaleOption',{scale:String(n)})}</option>)}</select>
     <select data-tve-post="relayModel" aria-label={t('studio.tve.post.relayModel')} disabled={disabled} value={value.relayModel??''} onFocus={onRead} onPointerDown={onRead} onChange={e=>set({relayModel:e.target.value})}>{!relayFiles(allow,'models',value.relayScale??2).includes(value.relayModel??'')&&<option value={value.relayModel??''}>{value.relayModel||t('studio.run.latent.choose')}</option>}{relayFiles(allow,'models',value.relayScale??2).map(m=><option key={m} value={m}>{m}</option>)}</select>
     <select data-tve-post="relayVae" aria-label={t('studio.tve.post.relayVae')} disabled={disabled} value={value.relayVae??''} onFocus={onRead} onPointerDown={onRead} onChange={e=>set({relayVae:e.target.value})}>{!relayFiles(allow,'vaes',value.relayScale??2).includes(value.relayVae??'')&&<option value={value.relayVae??''}>{value.relayVae||t('studio.run.latent.choose')}</option>}{relayFiles(allow,'vaes',value.relayScale??2).map(m=><option key={m} value={m}>{m}</option>)}</select>
    </div>
    <label className="wb-option-row">{t('studio.tve.post.relayDetail')}<input type="number" data-tve-post="relayDetail" disabled={disabled} min={0} max={1} step={0.05} value={relayDetailOf(value)} onChange={e=>{const n=Number(e.target.value);if(Number.isFinite(n))set({relayDetail:Math.min(1,Math.max(0,n))});}}/></label>
    <label className="wb-option-row"><input type="checkbox" data-tve-post="relayMemorySaver" disabled={disabled||!relayMemorySaverNode} checked={value.relayMemorySaver!==false} onFocus={onRead} onPointerDown={onRead} onChange={e=>set({relayMemorySaver:e.target.checked})}/>{t('studio.tve.post.relayMemorySaver')}</label>
    {!relayMemorySaverNode&&<small>{t('studio.tve.post.relayMemorySaverMissing')}</small>}
    <small>{t('studio.tve.post.relayMemorySaverHint')}</small>
    {allow&&!allow.relayVsr&&<small>{t('studio.tve.post.relayVsrOwned')}</small>}
    {relayIssueKey&&relayIssueKey!=='node'&&<small data-tve-post="relayIssue">{t(`studio.tve.post.relayIssue.${relayIssueKey}`)}</small>}
    {(['models','vaes'] as const).filter(kind=>!relayFiles(allow,kind,value.relayScale??2).length).map(kind=>{const scale=(value.relayScale===4?4:2) as 2|4,d=relayDownloads[kind];
     return <button key={kind} type="button" className="wb-dock-action" data-tve-post={`relayDownload-${kind}`} disabled={disabled} onClick={()=>onRelayDownload?onRelayDownload({kind,scale,entry:d.entry,target:d.target,file:d.files[scale]}):findInLibrary('RelayVSR')}>{t(kind==='models'?'studio.tve.post.relayGetModel':'studio.tve.post.relayGetVae',{scale:String(scale)})}</button>;})}
    <small>{t('studio.tve.post.relayVsrHint')}</small>
   </>}
  </div>}
  {show('relayVsr')&&<NameStage stage="relay" {...{value,onChange,disabled}}/>}
  {modelCard&&!section&&<label className="wb-option"><span>{t('studio.tve.post.model')}{badge}</span><select data-tve-post="upscaleModel" disabled={disabled} value={value.upscaleModel} onFocus={onRead} onPointerDown={onRead} onChange={e=>set({upscaleModel:e.target.value})}><option value="">{t('studio.tve.post.off')}</option>{(allow?.upscaleModels??[]).map(m=><option key={m} value={m}>{m}</option>)}{value.upscaleModel&&!allow?.upscaleModels?.includes(value.upscaleModel)&&<option value={value.upscaleModel}>{value.upscaleModel}</option>}</select></label>}
  {modelCard&&!section&&<NameStage stage="model" {...{value,onChange,disabled}}/>}
  {show('rtx')&&<div className="wb-option" data-tve-post="rtx"><span>{t('studio.tve.post.rtx')}{badge}</span>
   {!rtxNode&&<small data-tve-post="rtxUnavailable">{t(rtxCard?'studio.tve.post.rtxMissing':'studio.tve.post.rtxHardware')}</small>}
   {/* Not offered without an NVIDIA card; a remembered stage stays visible so it can be switched off. */}
   {(rtxCard||rtxRefine)&&<><label className="wb-option-row"><input type="checkbox" data-tve-post="denoise" disabled={disabled||!rtxNode&&(rtxCard||!value.denoise)} checked={value.denoise} onChange={e=>set({denoise:e.target.checked})}/>{t('studio.tve.post.denoise')}{value.denoise&&quality('denoiseQuality')}</label>
   <label className="wb-option-row"><input type="checkbox" data-tve-post="deblur" disabled={disabled||!rtxNode&&(rtxCard||!value.deblur)} checked={value.deblur} onChange={e=>set({deblur:e.target.checked})}/>{t('studio.tve.post.deblur')}{value.deblur&&quality('deblurQuality')}</label>
   <label className="wb-option-row"><input type="checkbox" data-tve-post="rtxUpscale" disabled={disabled||!rtxNode&&(rtxCard||!value.rtxUpscale)} checked={value.rtxUpscale} onChange={e=>set({rtxUpscale:e.target.checked})}/>{t('studio.tve.post.rtxUpscale')}</label></>}
   {value.rtxUpscale&&<div className="wb-option-row">
    <select data-tve-post="rtxMode" disabled={disabled} value={value.rtxMode} onChange={e=>set({rtxMode:e.target.value as TvePref['rtxMode']})}>{(modes.includes(value.rtxMode)?modes:[value.rtxMode,...modes]).map(m=><option key={m} value={m}>{m}</option>)}</select>
    {!value.rtxMode.startsWith('Streaming')&&quality('rtxQuality')}
    <input type="number" data-tve-post="rtxScale" aria-label={t('studio.run.upscale')} disabled={disabled} min={1} max={4} step={0.05} value={value.rtxScale} onChange={e=>{const n=Number(e.target.value);if(Number.isFinite(n))set({rtxScale:Math.min(4,Math.max(1,n))});}}/>
   </div>}
  </div>}
  {show('rtx')&&<NameStage stage="rtx" {...{value,onChange,disabled}}/>}
  {memory&&<div className="wb-option" data-tve-post="rtxMemory"><span>{t('studio.tve.post.rtxMemory')}{badge}</span>
   <label className="wb-option-row">{t('studio.tve.post.diskOutput')}
    <select data-tve-post="diskOutput" disabled={disabled} value={disk} onChange={e=>set({diskOutput:e.target.value as DiskOutputMode,useMmap:false})}>{diskChoices.map(m=><option key={m} value={m}>{t(`studio.tve.post.diskOutput.${m}`)}</option>)}</select>
   </label>
   {(value.denoise||value.deblur||value.rtxUpscale)&&<label className="wb-option-row">{t('studio.tve.post.chunkFrames')}<input type="number" data-tve-post="chunkFrames" disabled={disabled} min={1} max={1024} step={1} value={value.chunkFrames??16} onChange={e=>{const n=Number(e.target.value);if(Number.isInteger(n))set({chunkFrames:Math.min(1024,Math.max(1,n))});}}/></label>}
   <small>{t('studio.tve.post.rtxMemoryHint')}</small>
  </div>}
  {show('frameGen')&&<div className="wb-option" data-tve-post="frameGen"><span><label className="wb-option-row"><input type="checkbox" data-tve-post="frameGenEnabled" disabled={disabled||(!frameGenNode&&!rifeNode&&(rtxCard||!value.frameGen))} checked={value.frameGen} onChange={e=>set({frameGen:e.target.checked,...(e.target.checked&&!rtxCard?{engine:'rife' as const}:{})})}/>{t('studio.tve.post.frameGen')}</label>{badge}</span>
   {!rtxCard&&value.frameGen&&value.engine==='rtx'&&<small>{t('studio.tve.post.rtxHardware')}</small>}
   {value.frameGen&&<>
    <div className="wb-option-row">
     <select data-tve-post="engine" disabled={disabled} value={value.engine} onChange={e=>set({engine:e.target.value as TvePref['engine']})}>{(rtxCard||value.engine==='rtx')&&<option value="rtx" disabled={!frameGenNode}>{t('studio.tve.post.engineRtx')}</option>}<option value="rife" disabled={!rifeNode}>{t('studio.tve.post.engineRife')}</option></select>
     <input type="number" data-tve-post="multiplier" aria-label={t('studio.tve.post.multiplier')} disabled={disabled} min={2} max={16} step={1} value={value.multiplier} onChange={e=>{const n=Number(e.target.value);if(Number.isInteger(n))set({multiplier:Math.min(16,Math.max(2,n))});}}/>
     {value.engine==='rtx'?<select data-tve-post="mode" disabled={disabled} value={value.mode} onChange={e=>set({mode:e.target.value as TvePref['mode']})}>{frameGenModes.map(m=><option key={m} value={m}>{m}</option>)}</select>
     :rifeSelect('rifeModel')}
    </div>
    {fps!==undefined&&<small>{t('studio.tve.post.fpsHint',{from:String(fps),to:String(fps*value.multiplier)})}</small>}
   </>}
  </div>}
 </div>;
}
