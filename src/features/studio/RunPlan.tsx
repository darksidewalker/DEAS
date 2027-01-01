import { activeDials } from '../../lib/dials';
import { speedPlan, speedText } from '../../lib/overdrive';
import { savedSize } from '../../lib/resolution';
import type { ReactNode } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { isImageIntent, type JobIntent } from '../../lib/jobs';
import { isAceMusicFlashIntent, isAceMusicIntent, isMusicIntent } from '../../lib/musicIntent';
import { isVideoIntent, latentOutputSize, regenerateBlockSteps, regenerateStartOf, videoPostFrameRate } from '../../lib/videoIntent';
import type { MultiPassBlock } from '../../lib/multiPass';
import type { RegionSpec } from '../../lib/execution';
import { describeVideoPost } from './TvePostControls';

/** One region in words: its place in percent of the canvas (a painted mask by its file), strength and prompt. */
export const regionText=(r:RegionSpec,t:(key:string,values?:Record<string,string>)=>string)=>{
 const p=(v:number)=>String(+(v*100).toFixed(1));
 return t('studio.regions.plan',{place:r.area?`${p(r.area.x)}, ${p(r.area.y)} · ${p(r.area.width)} × ${p(r.area.height)} %`:r.mask??'',strength:String(r.weight??1),prompt:r.prompt});
};

/** Follow-up passes in one line. */
export const multiPassText=(m:MultiPassBlock,t:(key:string,values?:Record<string,string>)=>string)=>t('studio.run.multiPass.summary',{passes:String(m.passes),steps:String(m.steps),denoise:String(m.denoise)});

/** Authoring preview only: native preparation remains the validation/compilation authority. */
export function RunPlan({intent,pipeline,notices,outputRoot,inputNotes=[]}:{intent:JobIntent|null;pipeline:string;notices:string[];outputRoot?:string;inputNotes?:string[]}){
 const {t}=useI18n();
 const unknown=t('studio.plan.unresolved');
 const row=(label:string,value:ReactNode)=><div key={label}><dt>{t(label)}</dt><dd>{value===undefined||value===null||value===''?unknown:value}</dd></div>;
 const size=(s:{width:number;height:number})=>`${s.width} × ${s.height}`;
 const exact=intent&&'exactSize' in intent?intent.exactSize:undefined;
 const data=(v:unknown)=><details><summary>{t('studio.plan.details')}</summary><pre>{JSON.stringify(v,null,2)}</pre></details>;
 const yesNo=(v:boolean)=>t(v?'studio.plan.yes':'studio.plan.no');
 const run=intent&&!isMusicIntent(intent)&&isVideoIntent(intent)?intent:undefined,speedNow=run?.options?.speed;
 const h3=run&&'h3' in run?run.h3:undefined;
 const speed=run&&speedPlan({family:run.family,speed:speedNow,steps:run.steps,sampler:run.sampler,scheduler:run.scheduler,shiftVideo:h3?.shiftVideo??0,width:run.width,height:run.height,frames:run.frames,compile:!!run.options?.compile,cache:!!run.options?.cache,multiPass:!!run.multiPass,dials:'dials' in run&&activeDials(run.dials??[]).length>0,continuity:!!h3?.continuity&&(h3.continuity.capture===true||!!h3.continuity.sourceId),transition:!!h3&&'transition' in h3&&!!h3.transition});
 const optionRows=(o:NonNullable<JobIntent['options']>)=><>
  {o.attention&&row('studio.run.opt.attention',o.attention)}{o.sage&&row('studio.run.opt.attention',o.sage)}
  {o.cache&&<>{row('studio.run.opt.cache',o.cache.node)}{row('studio.run.opt.cache.threshold',o.cache.threshold)}</>}
  {speedNow&&<>{row('studio.run.opt.speed',t(`studio.speed.${speedNow}`))}<dd data-plan-speed>{speedText(speed!,t)}</dd></>}
  {o.compile&&row('studio.run.opt.compile',o.compile)}{o.vaeTile&&row('studio.run.opt.vae.tile',o.vaeTile)}
 </>;

 const stage=(id:string,body:ReactNode)=><li data-plan-stage={id}><h3>{t(`studio.plan.${id}`)}</h3><dl className="run-plan-facts">{body}</dl></li>;
 if(intent&&isMusicIntent(intent)){
  const music=intent,ace=isAceMusicIntent(music),flash=isAceMusicFlashIntent(music);
  // Music keeps the stage chain (input → model → prompt → ABC → generate → output) without any image/video fields.
  const settings=(o:object)=>Object.entries(o).map(([k,v])=>row(k==='cfgScale'?'studio.music.arCfg':`studio.music.${k}`,v));
  return <section className="feature-panel run-plan" aria-label={t('studio.tab.map')}>
   <div className="panel-heading"><h2>{t('studio.tab.map')}</h2><span>{t(`studio.run.pipe.${pipeline}`)}</span></div>
   <p>{t('studio.plan.notice')}</p>
   <ul className="run-plan-notices">{notices.map((s,i)=><li key={i}>{s}</li>)}</ul>
   <ol className="run-plan-stages">
    {(music.mode==='cover'||inputNotes.length>0)&&stage('input',<>{music.mode==='cover'&&<>{row('studio.music.source',music.sourceAudio)}{row('studio.music.audioEncoder',music.audioEncoder)}<dd>{t('studio.music.coverHint')}</dd></>}{inputNotes.map((s,i)=><dd key={i}>{s}</dd>)}</>)}
    {stage('model',<>{(ace||flash)&&row('studio.plan.family',music.family)}{row('studio.run.checkpoint',music.checkpoint)}{row('studio.run.textEncoder',music.diffusion?music.diffusion.textEncoder:t('studio.plan.checkpointParts'))}{music.diffusion?.textEncoder2&&row('studio.run.textEncoder2',music.diffusion.textEncoder2)}{row('studio.run.vae',music.diffusion?music.diffusion.vae:t('studio.plan.checkpointParts'))}</>)}
    {stage('prompt',<>{row('studio.music.style',music.style||'∅')}{row('studio.music.lyrics',music.lyrics||'∅')}</>)}
    {!ace&&!flash&&music.planning!=='off'&&stage('abc',<>{row('studio.music.planning',t(`studio.music.${music.planning}`))}{music.mode==='t2m'&&settings(music.abc)}</>)}
    {stage('generate',<>{row('studio.music.maxDuration',music.maxDuration)}{!ace&&!flash&&<dd>{t('studio.music.durationHint')}</dd>}{row('studio.run.seed',music.seed)}{!flash&&<>{row('studio.run.steps',music.steps)}{row('studio.run.cfg',music.cfg)}{row('studio.recipe.sampler',music.sampler)}{row('studio.recipe.scheduler',music.scheduler)}</>}{ace?Object.entries(music.ace).map(([k,v])=>row(`studio.music.ace.${k}`,typeof v==='boolean'?yesNo(v):v)):!flash&&settings(music.generation)}</>)}
    {music.audioEnhance&&stage('audioEnhance',<>{row('studio.audioEnhance.mode',t(`studio.audioEnhance.${music.audioEnhance.mode}`))}{row('studio.audioEnhance.profile',t(`studio.audioEnhance.${music.audioEnhance.profile}`))}{music.audioEnhance.mode==='stems'&&row('studio.audioEnhance.device',t(`studio.audioEnhance.device.${music.audioEnhance.device??'auto'}`))}<dd>{t('studio.audioEnhance.automatic')}</dd></>)}
    {stage('output',<>{row('studio.music.output','FLAC')}{row('settings.output',outputRoot)}{row('studio.run.opt.outputNaming',music.outputPrefix)}<dd>{t('studio.plan.outputPending')}</dd></>)}
   </ol>
   <details className="run-plan-intent"><summary>{t('studio.plan.intent')}</summary><pre data-plan-intent>{JSON.stringify(intent,null,2)}</pre></details>
  </section>;
 }
 const video=intent&&isVideoIntent(intent)?intent:null;
 const image=intent&&isImageIntent(intent)?intent:null;
 const dials=image?image.dials:video&&'dials' in video?video.dials:undefined;
 // H3 picture edits carry the same latent upscale block as H3 video.
 const latentUp=video?.latentUpscale?{family:video.family,base:video,u:video.latentUpscale}:image?.latentUpscale?{family:'minimax-h3' as const,base:image,u:image.latentUpscale}:null;
 const latentOut=latentUp&&latentOutputSize(latentUp.family,latentUp.base,latentUp.u);
 return <section className="feature-panel run-plan" aria-label={t('studio.tab.map')}>
  <div className="panel-heading"><h2>{t('studio.tab.map')}</h2><span>{t(`studio.run.pipe.${pipeline}`)}</span></div>
  <p>{t('studio.plan.notice')}</p>
  <ul className="run-plan-notices">{notices.map((s,i)=><li key={i}>{s}</li>)}</ul>
  {!intent?<p role="status">{unknown}</p>:<ol className="run-plan-stages">
   {(image?.inputImage||image?.imageReference||image?.nativeImageReference||video?.firstFrame||video?.lastFrame||video?.sourceVideo||(video?.family==='minimax-h3'||video?.family==='minimax-h3-hyperflow')&&(video.h3.references.length||video.h3.media?.length)||video?.family==='ltx-2'&&video.ltx.keyframes?.length||inputNotes.length>0)?stage('input',<>
    {image?.inputImage&&row('studio.run.pipe.input',image.inputImage)}
    {image?.imageReference&&row('studio.run.dock.references',<ul>{image.imageReference.images.map((r,i)=><li key={i}>{r.image} · {r.strength}</li>)}</ul>)}
    {image?.nativeImageReference&&row('studio.run.dock.references',<ul>{image.nativeImageReference.images.map((name,i)=><li key={i}>{name}</li>)}</ul>)}
    {image?.inputResize&&row('studio.run.resolution.scaling',<>{size(image.inputResize)} · {image.inputResize.crop}{data(image.inputResize)}</>)}
    {image?.inputLayers&&row('studio.editor.layers',<ul>{image.inputLayers.map((l,i)=><li key={i}>{l.image} · {l.width} × {l.height} · ({l.x}, {l.y})</li>)}</ul>)}
    {video?.firstFrame&&row('studio.plan.firstFrame',video.firstFrame)}
    {video?.lastFrame&&row('studio.run.video.lastFrame',video.lastFrame)}
    {video?.sourceVideo&&row('studio.run.video.source',video.sourceVideo)}
    {video?.family==='ltx-2'&&video.ltx.keyframes&&row('studio.run.video.refs',<ul>{video.ltx.keyframes.map((r,i)=><li key={i}>{r.image} · {t('studio.plan.frames')}: {r.frame} · {t('studio.run.video.refStrength')}: {r.strength}</li>)}</ul>)}
    {(video?.family==='minimax-h3'||video?.family==='minimax-h3-hyperflow')&&row('studio.run.video.refs',<ul>{video.h3.references.map((r,i)=><li key={`r${i}`}>{r.image} · {t('studio.plan.slot')}: {r.slot}</li>)}{video.h3.media?.map((r,i)=><li key={`m${i}`}>{r.file} · {r.type} · {t('studio.plan.slot')}: {r.slot}{r.mediaMode&&<> · {t(`studio.run.video.mode.${r.mediaMode}`)}</>}</li>)}</ul>)}
    {inputNotes.map((s,i)=><dd key={i}>{s}</dd>)}
   </>):null}
   {stage('model',<>
    {row('studio.run.checkpoint',image?.checkpoint??video?.model)}
    {image&&!image.diffusion&&<>{row('studio.run.textEncoder',t('studio.plan.checkpointParts'))}{row('studio.run.vae',t('studio.plan.checkpointParts'))}</>}
    {image?.imageReference&&row('studio.run.reference.vision',image.imageReference.visionModel)}
    {image?.diffusion&&<>{row('studio.run.textEncoder',image.diffusion.textEncoder)}{row('studio.run.vae',image.diffusion.vae)}</>}
    {video&&<>{row('studio.run.textEncoder',video.textEncoder)}{row('studio.run.vae',video.vae)}</>}
    {!!intent.loras?.length&&row('studio.run.loras',<ul>{intent.loras.map((l,i)=><li key={i}>{l.name} · {l.strength}{'target' in l&&l.target?` · ${t(`studio.run.video.loraTarget.${l.target}`)}`:''}</li>)}</ul>)}
    {!!dials?.length&&row('studio.run.dock.dials',<ul data-plan-dials>{dials.map((d,i)=><li key={i}>{d.dial} · {d.strength}{d.time?` · ${t('studio.dials.planCurve',{count:String(d.time.points.length)})}`:''}</li>)}</ul>)}
    {intent.options&&optionRows(intent.options)}
   </>)}
   {stage('prompt',<>{row('studio.run.positive',intent.positivePrompt||'∅')}{row('studio.run.negative',intent.negativePrompt||'∅')}
    {!!image?.regions?.length&&row('studio.regions.title',<ul data-plan-regions>{image.regions.map((r,i)=><li key={i}>{regionText(r,t)}</li>)}</ul>)}
    {image?.wildcard&&<>{row('wildcards.title',data(image.wildcard))}<dd>{t('studio.plan.wildcardPending')}</dd></>}
   </>)}
   {stage('generate',<>
    {row('studio.run.resolution.title',size(intent))}{row('studio.run.seed',intent.seed)}{row('studio.run.steps',intent.steps)}{row('studio.run.cfg',intent.cfg)}{row('studio.recipe.sampler',intent.sampler)}
    {image?.lyingSigma?.factor!==undefined&&image.lyingSigma.factor!==0&&<>{row('studio.run.lyingSigma',image.lyingSigma.factor)}{row('studio.run.lyingSigma.timing',`${image.lyingSigma.startPercent*100}% – ${image.lyingSigma.endPercent*100}%`)}</>}
    {row(image?.sigmas?'studio.run.opt.sigmas':'studio.recipe.scheduler',image?.sigmas?image.sigmas.join(', '):intent.scheduler)}
    {image?.denoise!==undefined&&row('studio.run.denoise',image.denoise)}
    {image?.h3Edit&&<>{row('studio.run.video.shiftVideo',image.h3Edit.shiftVideo)}{row('studio.run.video.shiftAudio',image.h3Edit.shiftAudio)}</>}
    {video&&<>{(video.family==='minimax-h3'||video.family==='minimax-h3-hyperflow')&&video.h3.continuity?.durationSeconds!==undefined?row('studio.run.cont.seconds',video.h3.continuity.durationSeconds):<>{row('studio.plan.frames',video.frames)}{row('studio.plan.duration',String((video.frames-1)/video.frameRate))}</>}{row('studio.run.video.fps',video.frameRate)}
     {video.chunks&&row('studio.run.opt.chunking',video.chunks)}
     {row('studio.plan.family',video.family)}
     {video.family==='ltx-2'&&<>{row('studio.run.video.passes',<ol>{Array.from({length:video.ltx.passes},(_,n)=><li key={n}>{t('studio.plan.pass',{n:String(n+1)})}{n===0?` · ${intent.steps} · ${intent.sampler}`:` · ${t('studio.plan.nativePass')}`}</li>)}</ol>)}{row('studio.run.video.textProjection',video.ltx.textProjection)}{video.ltx.spatialUpscaler!==undefined&&row('studio.run.video.upscaler',video.ltx.spatialUpscaler)}{video.ltx.sourceStrength!==undefined&&row('studio.run.video.sourceStrength',video.ltx.sourceStrength)}{video.ltx.keepSourceAudio&&row('studio.run.video.keepSourceAudio',t('studio.plan.yes'))}</>}
     {video.family==='wan'&&<>{row('studio.plan.lowModel',video.wan.lowModel)}{row('studio.run.video.shiftHigh',video.wan.shiftHigh)}{row('studio.run.video.shiftLow',video.wan.shiftLow)}{row('studio.run.video.highSteps',video.wan.refinerStep)}{row('studio.run.video.lowSteps',intent.steps-video.wan.refinerStep)}</>}
     {(video.family==='minimax-h3'||video.family==='minimax-h3-hyperflow')&&<>{row('studio.plan.mode',video.h3.mode)}{video.family==='minimax-h3'&&<>{row('studio.run.video.shiftVideo',video.h3.shiftVideo)}{row('studio.run.video.shiftAudio',video.h3.shiftAudio)}</>}{(video.h3.references.length>0||!!video.h3.media?.length)&&row('studio.run.resolution.scaling',video.h3.inputScaling??'Fill and crop')}{video.h3.continuity&&row('studio.run.dock.continuity',data(video.h3.continuity))}</>}
</>}
   </>)}
   {(image?.multiPass??video?.multiPass)&&(m=>stage('multiPass',<>{row('studio.run.multiPass.passes',m.passes)}{row('studio.run.multiPass.steps',m.steps)}{row('studio.run.multiPass.denoise',m.denoise)}{m.sigmas&&row('studio.run.opt.sigmas',m.sigmas.join(', '))}<dd>{t('studio.run.multiPass.plan')}</dd></>))((image?.multiPass??video?.multiPass)!)}
   {image?.refine&&stage('refine',<>{row('studio.run.resolution.title',size(image.refine))}{row('studio.run.post.denoise',image.refine.denoise)}{row('studio.run.steps',image.refine.sigmas?image.refine.sigmas.length-1:intent.steps)}{row('studio.run.post.model',image.refine.upscaleModel||t('studio.run.post.lanczos'))}
    {image.refine.sigmas&&row('studio.run.opt.sigmas',image.refine.sigmas.join(', '))}{image.refine.tiled&&row('studio.run.post.tiled',`${image.refine.tiled.tileWidth} × ${image.refine.tiled.tileHeight} · ${t('studio.plan.overlap')}: ${image.refine.tiled.overlap} px`)}</>)}
   {latentUp&&latentOut&&stage('latentUpscale',<>{latentUp.u.regenerate?.target!=='Original'&&row('studio.run.latent.model',latentUp.u.model)}{latentUp.u.regenerate?<>{row('studio.run.regenerate.lora',latentUp.u.regenerate.lora)}{row('studio.run.regenerate.strength',latentUp.u.regenerate.strength??1)}{row('studio.run.regenerate.denoise',regenerateStartOf(latentUp.u.regenerate))}{(n=>row('studio.run.regenerate.stepsRow',<span data-plan-regenerate-steps={n} role={n===0?'alert':undefined}>{n>0?String(n):t(latentUp.u.regenerate?.target==='Original'?'studio.run.regenerate.stepsNoneOriginal':'studio.run.regenerate.stepsNone')}</span>))(regenerateBlockSteps(latentUp.u.regenerate))}{latentUp.u.regenerate.sharpness!==undefined&&row('studio.run.regenerate.sharpness',latentUp.u.regenerate.sharpness)}{row('studio.run.regenerate.target',latentUp.u.regenerate.target==='Original'?t('studio.run.regenerate.original'):latentUp.u.regenerate.target)}{row('studio.run.latent.spatialTiling',yesNo(latentUp.u.regenerate.spatialTiling??true))}{row('studio.run.regenerate.singleWindow',yesNo(latentUp.u.regenerate.temporalChunking===false))}</>:row('studio.run.upscale',latentUp.u.scale)}{row('studio.run.resolution.title',size(latentOut))}{'steps' in latentUp.u&&<>{row('studio.run.latent.steps',latentUp.u.steps)}{row('studio.run.latent.denoise',latentUp.u.denoise)}{Object.entries(latentUp.u.advanced??{}).map(([k,v])=>row(`studio.run.latent.${k}`,typeof v==='boolean'?yesNo(v):v))}</>}<dd>{t(latentUp.u.regenerate?.target==='Original'?'studio.run.regenerate.originalHint':'studio.run.latent.hint',{width:String(latentOut.width),height:String(latentOut.height)})}</dd></>)}
   {video&&video.family!=='wan'&&stage('audio',<>{row('studio.run.video.audioVae',video.family==='ltx-2'?video.ltx.audioVae:video.h3.audioVae)}<dd>{t(h3?.audioOnly?'studio.run.opt.audioOnly.plan':'studio.plan.audioPending')}</dd></>)}
   {(image?.faceRefine||video?.faceRefine)&&stage('refine',<>{row('studio.samVideo.title',data(image?.faceRefine??video?.faceRefine))}<dd>{t(image?'studio.faceRefine.stillHint':'studio.faceRefine.autoHint')}</dd></>)}
   {video?.videoPost&&stage('tve',<>{row('studio.tve.post.title',describeVideoPost(video.videoPost))}{row('studio.tve.fps',`${video.frameRate} → ${videoPostFrameRate(video.frameRate,video.videoPost)}`)}<dd>{t('studio.tve.post.baselineHint')}</dd></>)}
   {video?.audioEnhance&&stage('audioEnhance',<>{row('studio.audioEnhance.mode',t(`studio.audioEnhance.${video.audioEnhance.mode}`))}{row('studio.audioEnhance.profile',t(`studio.audioEnhance.${video.audioEnhance.profile}`))}{video.audioEnhance.mode==='stems'&&row('studio.audioEnhance.device',t(`studio.audioEnhance.device.${video.audioEnhance.device??'auto'}`))}<dd>{t('studio.audioEnhance.automatic')}</dd></>)}
   {stage('output',<>{h3?.audioOnly?row('studio.music.output','FLAC'):row('studio.run.resolution.title',size(savedSize(exact,intent,latentOut??video??image?.refine??intent)))}{row('settings.output',outputRoot)}{row('studio.run.opt.outputNaming',intent.outputPrefix)}
    {h3?.audioOnly?null:video?<>{(['codec','container','bitDepth','quality','audioCodec','audioBitrate','saveFirstFrame','saveLastFrame'] as const).map(k=>row(`studio.run.opt.output.${k}`,typeof video.output[k]==='boolean'?yesNo(video.output[k] as boolean):video.output[k]==='Auto'?`${t('studio.run.opt.output.auto')} · ${unknown}`:video.output[k]))}</>:<>{image?.previewOnly&&row('studio.run.opt.previewOnly',t('studio.run.opt.previewOnly.plan'))}{row('studio.run.opt.output.imageFormat',image?.imageFormat??'png')}{row('studio.run.opt.output.imageCompression',image?.imageCompression??44)}</>}
    <dd>{t('studio.plan.outputPending')}</dd>
   </>)}
  </ol>}
  {intent&&<details className="run-plan-intent"><summary>{t('studio.plan.intent')}</summary><pre data-plan-intent>{JSON.stringify(intent,null,2)}</pre></details>}
 </section>;
}
