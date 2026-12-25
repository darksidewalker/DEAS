import { useEffect, useRef, useState } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { cancelRefMod, decodeRefMod, keepRefModFile, readRefModContents, refModDecodeStatus, type RefModContents, type RefModFile, type RefModMember } from '../../lib/jobs';
import { describeMedia, itemFromEntry, type MediaItem } from '../../lib/media';
import { NativeVideo, nativeVideo } from './NativeVideo';
import { ReferenceThumbnail } from './ReferenceThumbnail';
import { StepVideo } from './StepVideo';
import type { RefModBackend } from './RefModCreate';

type Phase='queued'|'running'|'done'|'failed'|'cancelled';
type Row={phase:Phase;prompt?:string;files?:RefModFile[];error?:string};
type Kept={path?:string;busy?:boolean;error?:string;tried?:boolean};
const message=(e:unknown)=>e instanceof Error?e.message:String(e);
const fileItem=(f:RefModFile):MediaItem=>({name:f.name,path:f.path,src:convertFileSrc(f.path),media:f.media});

export interface RefModContentProps { endpoint:string; name:string; backend:RefModBackend; /** Media kinds the open pipeline takes as references. */ accepts:(media:RefModFile['media'])=>boolean; /** Adds a saved file through the panel's own reference rules. */ onUse:(item:MediaItem,member:RefModMember)=>void; used:(path:string)=>boolean }

/** What a saved RefMod holds. Opening reads the file header; only *Preview selected* loads a VAE and decodes, one member per job. */
export function RefModContent({endpoint,name,backend,accepts,onUse,used}:RefModContentProps){
 const {t}=useI18n();
 const [contents,setContents]=useState<RefModContents|null>(null),[error,setError]=useState('');
 const [picked,setPicked]=useState<Set<number>>(new Set()),[rows,setRows]=useState<Record<number,Row>>({}),[kept,setKept]=useState<Record<string,Kept>>({});
 const [run,setRun]=useState<{done:number;total:number;member:number}|null>(null),[open,setOpen]=useState('');
 const alive=useRef(true),active=useRef<{stop:boolean;prompt:string}|null>(null);
 useEffect(()=>{
  alive.current=true;
  readRefModContents(endpoint,name).then(c=>{if(alive.current){setContents(c);setPicked(new Set(c.members.filter(m=>!m.problem).map(m=>m.index)));}},e=>{if(alive.current)setError(message(e));});
  // Closing the dialog drops the previews, so the job that makes them is stopped too.
  return()=>{alive.current=false;if(active.current)void stop(active.current).catch(()=>{});};
 },[endpoint,name]);
 async function stop(job:{stop:boolean;prompt:string}){job.stop=true;if(job.prompt)await cancelRefMod(endpoint,job.prompt);}
 const row=(n:number,next:Row)=>{if(alive.current)setRows(r=>({...r,[n]:next}));};
 const vae=backend.vae||backend.vaes?.[0]||'',audioVae=backend.audioVae||backend.audioVaes?.[0]||'';
 const members=contents?.members??[],chosen=members.filter(m=>picked.has(m.index)&&!m.problem);
 const reason=!chosen.length?'studio.run.video.refmodContentNothing':chosen.some(m=>m.output!=='audio')&&!vae?'studio.run.video.refmodNeedsVae':chosen.some(m=>m.output==='audio'||m.sound!==undefined)&&!audioVae?'studio.run.video.refmodNeedsAudioVae':'';
 async function preview(){
  const job={stop:false,prompt:''};active.current=job;setError('');
  for(const [done,m] of chosen.entries()){
   if(job.stop)break;
   if(alive.current)setRun({done,total:chosen.length,member:m.index});
   row(m.index,{phase:'queued'});
   try{
    const {promptId}=await decodeRefMod(endpoint,{name,identity:contents!.identity,member:m.index,...(m.output!=='audio'?{vae}:{}),...(m.output==='audio'||m.sound!==undefined?{audioVae}:{})},backend.modelsDir);
    job.prompt=promptId;
    if(job.stop)await stop(job).catch(e=>{if(alive.current)setError(message(e));});
    for(;;){
     const s=await refModDecodeStatus(endpoint,promptId);
     // Polled to its end even after closing: the backend job stays owned until it is known to be over.
     if(s.state==='done'){row(m.index,{phase:'done',prompt:promptId,files:s.files});if(alive.current&&!done&&s.files.length)setOpen(`${promptId}:0`);break;}
     if(s.state==='failed'){row(m.index,{phase:'failed',error:s.error});break;}
     if(s.state==='cancelled'||s.state==='missing'){row(m.index,{phase:'cancelled'});break;}
     row(m.index,{phase:s.state});
     await new Promise(resolve=>setTimeout(resolve,1000));
    }
   }catch(e){row(m.index,{phase:'failed',error:message(e)});}
   job.prompt='';
  }
  active.current=null;if(alive.current)setRun(null);
 }
 const setFile=(key:string,x:Kept)=>{if(alive.current)setKept(k=>({...k,[key]:{...k[key],...x}}));};
 async function save(prompt:string,index:number):Promise<string|undefined>{
  const key=`${prompt}:${index}`;if(kept[key]?.path)return kept[key].path;
  setFile(key,{busy:true,error:undefined});
  try{const path=await keepRefModFile(prompt,index);setFile(key,{path,busy:false});backend.onKept?.();return path;}
  catch(e){setFile(key,{busy:false,error:message(e)});}
 }
 async function use(m:RefModMember,prompt:string,index:number){
  const key=`${prompt}:${index}`,path=await save(prompt,index);if(!path)return;
  try{const item=(await describeMedia([path])).map(itemFromEntry).find(Boolean);if(item){onUse(item,m);setFile(key,{tried:true});}}
  catch(e){setFile(key,{error:message(e)});}
 }
 const unsaved=members.flatMap(m=>(rows[m.index]?.files??[]).flatMap((_,i)=>{const prompt=rows[m.index].prompt!;return kept[`${prompt}:${i}`]?.path?[]:[[prompt,i] as const];}));
 const facts=(m:RefModMember)=>[m.width&&m.height?`${m.width} × ${m.height}`:'',(m.pictures??0)>1?t('studio.run.video.refmodPictures',{count:String(m.pictures)}):'',m.frames?t('studio.run.video.refmodFrames',{count:String(m.frames)}):'',m.seconds?`${m.seconds.toFixed(2)} s`:'',m.sound!==undefined?t('studio.run.video.refmodWithSound',{n:String(m.sound+1)}):''].filter(Boolean).join(' · ');
 const viewer=(f:RefModFile)=>f.media==='image'?<img src={convertFileSrc(f.path)} alt={f.name}/>
  :f.media==='video'?<StepVideo path={f.path} src={convertFileSrc(f.path)} label={f.name}/>
  :nativeVideo()?<NativeVideo source={{path:f.path}} label={f.name} audioOnly/>:<audio controls src={convertFileSrc(f.path)} aria-label={f.name}/>;
 return <div className="refmod-create refmod-content" data-refmod-content>
  <p className="media-help">{t('studio.run.video.refmodContentHint')}</p>
  {contents?.description&&<p>{contents.description}</p>}
  {!contents&&!error&&<p role="status">{t('studio.run.video.refmodContentReading')}</p>}
  {contents&&<div className="wb-ref-toolbar">
   <button type="button" className="wb-dock-action" data-refmod-preview disabled={!!run||!!reason} title={reason?t(reason):undefined} onClick={()=>void preview()}>{t('studio.run.video.refmodPreviewRun',{count:String(chosen.length)})}</button>
   {run&&<button type="button" className="wb-dock-action" data-refmod-preview-cancel onClick={()=>{if(active.current)stop(active.current).catch(e=>{if(alive.current)setError(message(e));});}}>{t('studio.run.video.refmodPreviewCancel')}</button>}
   {unsaved.length>1&&<button type="button" className="wb-dock-action" data-refmod-save-all disabled={!!run} onClick={()=>void(async()=>{for(const [prompt,i] of unsaved)if(!await save(prompt,i))return;})()}>{t('studio.run.video.refmodSaveAll',{count:String(unsaved.length)})}</button>}
   {run&&<progress max={run.total} value={run.done} aria-label={t('studio.run.video.refmodPreviewProgress',{n:String(run.member+1),done:String(run.done+1),total:String(run.total)})}/>}
  </div>}
  {reason&&contents&&!run&&<p className="media-help">{t(reason)}</p>}
  <p role="status" data-refmod-content-status>{run?t('studio.run.video.refmodPreviewProgress',{n:String(run.member+1),done:String(run.done+1),total:String(run.total)}):''}</p>
  {error&&<p className="error-message" role="alert">{error}</p>}
  <ul className="refmod-create-members">{members.map(m=>{
   const state=rows[m.index],title=t('studio.run.video.refmodMember',{n:String(m.index+1),kind:t(`studio.run.video.refmodKind.${m.output}`)});
   return <li key={m.index} data-refmod-member={m.index}>
    <label><input type="checkbox" checked={picked.has(m.index)&&!m.problem} disabled={!!run||!!m.problem} onChange={e=>setPicked(p=>{const next=new Set(p);if(e.target.checked)next.add(m.index);else next.delete(m.index);return next;})}/><span className="media-mark">{title}</span> <span>{facts(m)}</span></label>
    {m.description&&<p>{m.description}</p>}
    {m.problem&&<p className="media-help">{t(m.problem==='too-large'?'studio.run.video.refmodTooLarge':'studio.run.video.refmodDamaged')}</p>}
    {state&&state.phase!=='done'&&<p className={state.phase==='failed'?'error-message':'media-help'} role={state.phase==='failed'?'alert':undefined}>{state.phase==='failed'?state.error:t(`studio.run.video.refmodPreview.${state.phase}`)}</p>}
    {state?.files&&<ul className="refmod-content-files">{state.files.map((f,i)=>{
     const key=`${state.prompt}:${i}`,held=kept[key]??{};
     return <li key={key} data-refmod-file={f.name} data-open={open===key||undefined}>
      <button type="button" className="reference-thumb" aria-expanded={open===key} aria-label={t('studio.run.reference.preview',{name:f.name})} onClick={()=>setOpen(o=>o===key?'':key)}><ReferenceThumbnail reference={{item:fileItem(f),second:0,strength:1,mediaMode:'video'}}/></button>
      <span className="reference-card-name" title={held.path??f.name}>{f.name}</span>
      <button type="button" className="wb-dock-action" data-refmod-save disabled={held.busy||!!held.path} aria-label={t('studio.run.video.refmodSaveOf',{name:f.name})} onClick={()=>void save(state.prompt!,i)}>{t(held.path?'studio.run.video.refmodKept':'studio.run.video.refmodSave')}</button>
      {accepts(f.media)&&<button type="button" className="wb-dock-action" data-refmod-use disabled={held.busy||!!held.path&&used(held.path)} aria-label={t('studio.run.video.refmodUseOf',{name:f.name})} onClick={()=>void use(m,state.prompt!,i)}>{t('studio.run.video.refmodUse')}</button>}
      {held.tried&&!!held.path&&!used(held.path)&&<p className="media-help" role="status">{t('studio.run.video.refmodNotAdded')}</p>}
      {held.error&&<p className="error-message" role="alert">{held.error}</p>}
      {open===key&&<div className="refmod-content-viewer">{viewer(f)}</div>}
     </li>;})}</ul>}
   </li>;})}</ul>
 </div>;
}
