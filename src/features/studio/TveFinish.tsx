import { revealLabel } from '../../lib/host';
import { useEffect, useRef, useState } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { WebFrameVideo } from './WebFrameVideo';
import { cutAround, rateOf } from '../../lib/frameStep';
import { NativeVideo, nativeVideo, type NativeVideoControl } from './NativeVideo';
import { openRelease } from '../../lib/media';
import { cancelFinish, saveSound, finishPositions, finishQualities, finishStatus, pickWatermark, planFinish, previewFinish, startFinish,
 type FinishClip, type FinishClipInfo, type FinishPosition, type FinishWatermark, type FinishQuality, type FinishRequest, type FinishStatus, type FinishVerdict } from '../../lib/tveFinish';
import { isBoolean, oneOf, readPref, usePref } from '../../lib/preferences';

// Millisecond precision: frame-exact cuts (Set start/end here, one-frame strip steps) must not drift by 10 ms roundings.
const round=(v:number)=>Math.round(v*1000)/1000;
const CODES=['TVE_FINISH_TOOL','TVE_FINISH_BUSY','TVE_FINISH_WRITE','TVE_FINISH_FFMPEG','TVE_FINISH_TRIM','TVE_FINISH_WATERMARK','TVE_FINISH_CLIP','TVE_FINISH_PLAN'];
const num=(v:unknown,min:number,max:number,fallback:number)=>typeof v==='number'&&Number.isFinite(v)&&v>=min&&v<=max?v:fallback;

/** Plays the picked clip between its trim points: the native player's crop on Linux, a seeking <video> elsewhere. Steps frame by
 * frame and sets a trim point on the frame on screen, half a frame away from its boundaries (`cutAround`, PLAN L-07 F2). */
/** The clip TrimmedPreview plays: a Finish row or a queue item with its inspection. */
export interface TrimmedClip {path:string;name:string;info:FinishClipInfo|null;start:number;end:number}
export function TrimmedPreview({row,onTrim,disabled}:{row:TrimmedClip;onTrim:(change:{start?:number;end?:number})=>void;disabled:boolean}){
 const {t}=useI18n();
 const control=useRef<NativeVideoControl|null>(null);
 const video=useRef<HTMLVideoElement|null>(null);
 const fps=row.info?rateOf(row.info.fpsNumerator,row.info.fpsDenominator):0;
 const [position,setPosition]=useState(0);
 useEffect(()=>setPosition(0),[row.path]);
 const play=()=>{
  if(nativeVideo()){control.current?.playCrop(row.start,row.end);return;}
  const el=video.current;if(!el)return;
  el.currentTime=row.start;void el.play?.()?.catch(()=>{});
 };
 const seconds=row.info?.seconds??0;
 const cut=fps>0?cutAround(position,fps):null;
 const canStart=!!cut&&round(cut.start)<row.end-0.05;
 const canEnd=!!cut&&round(Math.min(cut.end,seconds))>row.start+0.05;
 return <div className="tve-finish-preview" data-tve-finish-player>
  {nativeVideo()?<NativeVideo key={row.path} source={{path:row.path}} label={row.name} active controlRef={control} frameStep onStatus={s=>setPosition(s.position)}/>
   :<WebFrameVideo key={row.path} path={row.path} src={isTauri()?convertFileSrc(row.path):row.path} label={row.name} fps={fps} videoRef={video} onPosition={at=>setPosition(at)}
     video={{onTimeUpdate:e=>{if(e.currentTarget.currentTime>=row.end&&!e.currentTarget.paused)e.currentTarget.pause();}}}/>}
  <div className="tve-finish-preview-actions">
   <button type="button" className="wb-dock-action" data-tve-finish-play onClick={play}>{t('studio.tve.finish.playTrimmed')}</button>
   <button type="button" className="wb-dock-action" data-tve-finish-set-start disabled={disabled||!canStart} title={t('studio.tve.finish.setStartHint')} onClick={()=>{if(cut)onTrim({start:round(cut.start)});}}>{t('studio.tve.finish.setStart')}</button>
   <button type="button" className="wb-dock-action" data-tve-finish-set-end disabled={disabled||!canEnd} title={t('studio.tve.finish.setEndHint')} onClick={()=>{if(cut)onTrim({end:round(Math.min(cut.end,seconds))});}}>{t('studio.tve.finish.setEnd')}</button>
  </div>
 </div>;
}

/** The Finish settings FinishOutput shows, read without mounting it (the queue's Process runs exports, PLAN P-09c).
 * Same keys and validators as FinishOutput; the watermark only when it is on and a PNG is chosen. */
export function readFinishSettings():{quality:FinishQuality;watermark?:FinishWatermark}{
 const quality=readPref<FinishQuality>('tve.finish.quality','balanced',oneOf(...finishQualities));
 const marked=readPref<boolean>('tve.finish.watermark',false,isBoolean);
 const path=readPref<string>('tve.finish.watermarkPath','',(v):v is string=>typeof v==='string'&&v.length<4096);
 if(!marked||!path)return {quality};
 return {quality,watermark:{path,
  position:readPref<FinishPosition>('tve.finish.position','bottom-right',oneOf(...finishPositions)),
  size:readPref<number>('tve.finish.size',12,(v):v is number=>num(v,2,50,-1)!==-1),
  opacity:readPref<number>('tve.finish.opacity',80,(v):v is number=>num(v,0,100,-1)!==-1),
  margin:readPref<number>('tve.finish.margin',3,(v):v is number=>num(v,0,20,-1)!==-1)}};
}

/** Finish's output half (PLAN P-09b2b): watermark, quality, verdict, explicit export with progress/Stop and the finished job's
 * actions. `clips` null = not ready. Shared by the Finish clip list and the TVE processing queue. */
export function FinishOutput({clips,previewIndex=0,onRunning,onWatermark}:{clips:FinishClip[]|null;previewIndex?:number;onRunning?:(running:boolean)=>void;/** Reports the watermark switch (the queue shows it in every item's chips). */onWatermark?:(on:boolean)=>void}){
 const {t}=useI18n();
 const native=isTauri();
 const say=(e:unknown)=>{const code=String(e).replace(/^Error: /,'');return CODES.includes(code)?t(`studio.tve.finish.error.${code}`):code;};
 const [quality,setQuality]=usePref<FinishQuality>('tve.finish.quality','balanced',oneOf(...finishQualities));
 const [marked,setMarked]=usePref<boolean>('tve.finish.watermark',false,isBoolean);
 const [markPath,setMarkPath]=usePref<string>('tve.finish.watermarkPath','',(v):v is string=>typeof v==='string'&&v.length<4096);
 const [position,setPosition]=usePref<FinishPosition>('tve.finish.position','bottom-right',oneOf(...finishPositions));
 const [size,setSize]=usePref<number>('tve.finish.size',12,(v):v is number=>num(v,2,50,-1)!==-1);
 const [opacity,setOpacity]=usePref<number>('tve.finish.opacity',80,(v):v is number=>num(v,0,100,-1)!==-1);
 const [margin,setMargin]=usePref<number>('tve.finish.margin',3,(v):v is number=>num(v,0,20,-1)!==-1);
 const [verdict,setVerdict]=useState<FinishVerdict|null>(null);
 const [verdictError,setVerdictError]=useState('');
 const [still,setStill]=useState('');
 const [stillBusy,setStillBusy]=useState(false);
 const [job,setJob]=useState<FinishStatus|null>(null);
 const [error,setError]=useState('');
 const running=job?.state==='running';
 useEffect(()=>{onRunning?.(!!running);},[running]); // eslint-disable-line react-hooks/exhaustive-deps
 useEffect(()=>{onWatermark?.(marked&&!!markPath);},[marked,markPath]); // eslint-disable-line react-hooks/exhaustive-deps
 const ready=!!clips&&clips.length>0;
 const request=():FinishRequest=>({clips:clips??[],quality,...(marked&&markPath?{watermark:{path:markPath,position,size,opacity,margin}}:{})});
 const requestKey=ready?JSON.stringify(request()):'';
 useEffect(()=>{
  setVerdict(null);setVerdictError('');setStill('');
  if(!requestKey||!native)return;
  let alive=true;
  const timer=setTimeout(()=>{planFinish(JSON.parse(requestKey)).then(v=>{if(alive)setVerdict(v);},e=>{if(alive)setVerdictError(say(e));});},250);
  return()=>{alive=false;clearTimeout(timer);};
 },[requestKey,native]);
 // A job outlives the tab: pick it up again and poll while it runs.
 useEffect(()=>{if(native)void finishStatus().then(s=>{if(s)setJob(s);},()=>{});},[native]);
 useEffect(()=>{
  if(!running)return;
  const timer=setInterval(()=>{void finishStatus().then(s=>{if(s)setJob(s);},()=>{});},500);
  return()=>clearInterval(timer);
 },[running]);
 const run=async()=>{
  setError('');
  try{const status=await startFinish(request(),t('studio.tve.finish.saveTitle'));if(status)setJob(status);}
  catch(e){setError(say(e));}
 };
 const saveSoundOnly=async()=>{
  setError('');
  try{await saveSound(request().clips,t('studio.tve.finish.soundTitle'));}
  catch(e){setError(say(e));}
 };
 const preview=async()=>{
  if(!ready)return;setStillBusy(true);setError('');
  try{const path=await previewFinish(request(),Math.min(previewIndex,(clips?.length??1)-1),0);setStill(convertFileSrc(path));}
  catch(e){setError(say(e));}
  finally{setStillBusy(false);}
 };
 const choose=async()=>{
  try{const path=await pickWatermark(t('studio.tve.finish.watermarkTitle'));if(path){setMarkPath(path);setMarked(true);}}
  catch(e){setError(say(e));}
 };
 const reason=verdict?.reason?t(`studio.tve.finish.reason.${verdict.reason}`):'';
 return <>
  <fieldset className="tve-finish-mark" disabled={running}>
   <legend><label><input type="checkbox" data-tve-finish-watermark checked={marked} onChange={e=>setMarked(e.target.checked)}/>{t('studio.tve.finish.watermark')}</label></legend>
   {/* Owner click-through 2026-12-18: the controls render only while the switch is on, so an empty Finish stays compact and the columns keep their height. */}
   {marked&&<>
   <div className="tve-finish-row">
    <button type="button" className="wb-dock-action" data-tve-finish-pick disabled={!native} onClick={()=>void choose()}>{t('studio.tve.finish.pick')}</button>
    <span className="field-help" title={markPath}>{markPath?markPath.split(/[\\/]/).at(-1):t('studio.tve.finish.noWatermark')}</span>
   </div>
   <div className="tve-finish-row">
    <label>{t('studio.tve.finish.position')}<select value={position} disabled={!marked} onChange={e=>setPosition(e.target.value as FinishPosition)}>{finishPositions.map(p=><option key={p} value={p}>{t(`studio.tve.finish.at.${p}`)}</option>)}</select></label>
    <label>{t('studio.tve.finish.size',{value:size})}<input type="range" min={2} max={50} value={size} disabled={!marked} onChange={e=>setSize(Number(e.target.value))}/></label>
    <label>{t('studio.tve.finish.opacity',{value:opacity})}<input type="range" min={0} max={100} value={opacity} disabled={!marked} onChange={e=>setOpacity(Number(e.target.value))}/></label>
    <label>{t('studio.tve.finish.margin',{value:margin})}<input type="range" min={0} max={20} value={margin} disabled={!marked} onChange={e=>setMargin(Number(e.target.value))}/></label>
   </div>
   <button type="button" className="wb-dock-action" data-tve-finish-preview disabled={!native||!ready||stillBusy} title={t('studio.tve.finish.previewHint')} onClick={()=>void preview()}>{t(stillBusy?'studio.tve.finish.previewing':'studio.tve.finish.preview')}</button>
   {still&&<img className="tve-finish-still" src={still} alt={t('studio.tve.finish.previewAlt')}/>}
   </>}
  </fieldset>
  <div className="tve-finish-row">
   <label>{t('studio.tve.finish.quality')}<select value={quality} disabled={running} onChange={e=>setQuality(e.target.value as FinishQuality)}>{finishQualities.map(q=><option key={q} value={q}>{t(`studio.tve.finish.q.${q}`)}</option>)}</select></label>
  </div>
  {verdict&&<p className="field-help" data-tve-finish-verdict={verdict.mode} role="status">{verdict.mode==='copy'?t('studio.tve.finish.copy',{seconds:verdict.seconds.toFixed(2)}):t('studio.tve.finish.encode',{seconds:verdict.seconds.toFixed(2),width:verdict.width,height:verdict.height,reason})}</p>}
  {verdictError&&<p className="error-message" role="alert">{verdictError}</p>}
  <div className="tve-finish-row">
   <button type="button" className="action-button" data-tve-finish-run disabled={!native||!ready||running||!verdict} title={t('studio.tve.finish.runHint')} onClick={()=>void run()}>{t('studio.tve.finish.run')}</button>
   <button type="button" className="action-button" data-tve-finish-sound disabled={!native||!ready||running} title={t('studio.tve.finish.soundHint')} onClick={()=>void saveSoundOnly()}>{t('studio.tve.finish.saveSound')}</button>
   {running&&<button type="button" className="wb-dock-action" data-tve-finish-stop onClick={()=>void cancelFinish(job!.id)}>{t('studio.tve.finish.stop')}</button>}
   {job&&<progress max={1} value={job.progress} aria-label={t('studio.tve.finish.progress')}/>}
  </div>
  {job&&<p className={job.state==='failed'?'error-message':'field-help'} role={job.state==='failed'?'alert':'status'} data-tve-finish-state={job.state}>
   {job.state==='running'?t('studio.tve.finish.running',{percent:Math.round(job.progress*100)})
    :job.state==='succeeded'?t('studio.tve.finish.done',{path:job.path??''})
    :job.state==='cancelled'?t('studio.tve.finish.cancelled'):t('studio.tve.finish.failed',{error:say(job.error??'')})}
   {job.state==='succeeded'&&job.path&&<> <button type="button" className="wb-dock-action" onClick={()=>void invoke('native_media_reveal',{path:job.path}).catch(e=>setError(say(e)))}>{revealLabel(t('media.reveal'))}</button> <button type="button" className="wb-dock-action" data-tve-finish-release title={t('studio.tve.finish.recordReleaseHint')} onClick={()=>openRelease(job.path!)}>{t('studio.tve.finish.recordRelease')}</button></>}
  </p>}
  {error&&<p className="error-message" role="alert">{error}</p>}
 </>;
}
