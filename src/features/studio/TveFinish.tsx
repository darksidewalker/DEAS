import { useEffect, useRef, useState } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { TrimStrip } from './TrimStrip';
import { WebFrameVideo } from './WebFrameVideo';
import { cutAround, rateOf } from '../../lib/frameStep';
import { NativeVideo, nativeVideo, type NativeVideoControl } from './NativeVideo';
import { normalizedMediaPath, openRelease, type MediaDeletion, type MediaItem, type MediaRelocation } from '../../lib/media';
import { cancelFinish, finishPositions, finishQualities, finishStatus, inspectFinishClips, pickWatermark, planFinish, previewFinish, startFinish,
 type FinishClip, type FinishClipInfo, type FinishPosition, type FinishQuality, type FinishRequest, type FinishStatus, type FinishVerdict } from '../../lib/tveFinish';
import { isBoolean, oneOf, usePref } from '../../lib/preferences';

const MAX_CLIPS=60;
interface Row {key:string;path:string;name:string;info:FinishClipInfo|null;error:string;start:number;end:number;audio:boolean}
// Millisecond precision: frame-exact cuts (Set start/end here, one-frame strip steps) must not drift by 10 ms roundings.
const round=(v:number)=>Math.round(v*1000)/1000;
const clock=(s:number)=>`${Math.floor(s/60)}:${(s%60).toFixed(2).padStart(5,'0')}`;
const CODES=['TVE_FINISH_TOOL','TVE_FINISH_BUSY','TVE_FINISH_WRITE','TVE_FINISH_FFMPEG','TVE_FINISH_TRIM','TVE_FINISH_WATERMARK','TVE_FINISH_CLIP','TVE_FINISH_PLAN'];
const num=(v:unknown,min:number,max:number,fallback:number)=>typeof v==='number'&&Number.isFinite(v)&&v>=min&&v<=max?v:fallback;

/** Plays the picked clip between its trim points: the native player's crop on Linux, a seeking <video> elsewhere. Steps frame by
 * frame and sets a trim point on the frame on screen, half a frame away from its boundaries (`cutAround`, PLAN L-07 F2). */
function TrimmedPreview({row,onTrim,disabled}:{row:Row;onTrim:(change:Partial<Row>)=>void;disabled:boolean}){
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

/**
 * TVE → Finish (PLAN L-06 M7): a clip list from Media (Send to TVE Finish) or the picked TVE source, per-clip trim and sound,
 * order, an optional PNG watermark with a preview still, a quality preset and one explicit export with progress and Stop.
 * Nothing runs before Export…; the result goes to a file chosen in the Save dialog and never replaces an existing file.
 */
export function TveFinish({picked,incoming}:{picked:MediaItem|null;incoming?:{items:MediaItem[];n:number}}){
 const {t}=useI18n();
 const native=isTauri();
 const say=(e:unknown)=>{const code=String(e).replace(/^Error: /,'');return CODES.includes(code)?t(`studio.tve.finish.error.${code}`):code;};
 const [rows,setRows]=useState<Row[]>([]);
 const [current,setCurrent]=useState('');
 const [running,setRunning]=useState(false);
 const counter=useRef(0);
 const add=(items:MediaItem[])=>{
  const fresh=items.filter(i=>i.media==='video'&&i.path).slice(0,Math.max(0,MAX_CLIPS-rows.length));
  if(!fresh.length)return;
  const added:Row[]=fresh.map(i=>({key:`c${++counter.current}`,path:i.path!,name:i.name,info:null,error:'',start:0,end:0,audio:true}));
  setRows(old=>[...old,...added]);setCurrent(added[0].key);
  void Promise.allSettled(added.map(row=>inspectFinishClips([row.path]).then(([info])=>info))).then(results=>{
   setRows(old=>old.map(row=>{const i=added.findIndex(a=>a.key===row.key);if(i<0)return row;const r=results[i];
    return r.status==='fulfilled'?{...row,info:r.value,end:round(r.value.seconds),audio:r.value.hasAudio}:{...row,error:say(r.reason)};}));
  });
 };
 const addRef=useRef(add);addRef.current=add;
 useEffect(()=>{if(incoming?.items.length)addRef.current(incoming.items);},[incoming?.n]); // eslint-disable-line react-hooks/exhaustive-deps
 // Files deleted or moved elsewhere in DEAS leave or follow the list.
 useEffect(()=>{
  const removed=(event:Event)=>{const gone=new Set((event as CustomEvent<MediaDeletion>).detail.deleted.map(normalizedMediaPath));setRows(old=>old.filter(r=>!gone.has(normalizedMediaPath(r.path))));};
  const moved=(event:Event)=>{const m=(event as CustomEvent<MediaRelocation>).detail;setRows(old=>old.map(r=>r.path===m.oldPath?{...r,path:m.path,name:m.path.split(/[\\/]/).at(-1)??r.name}:r));};
  window.addEventListener('deas-media-deleted',removed);window.addEventListener('deas-media-relocated',moved);
  return()=>{window.removeEventListener('deas-media-deleted',removed);window.removeEventListener('deas-media-relocated',moved);};
 },[]);
 const ready=rows.length>0&&rows.every(r=>r.info&&!r.error);
 const clips:FinishClip[]|null=ready?rows.map(r=>({path:r.path,start:r.start,end:r.end,audio:r.audio})):null;
 const patch=(key:string,change:Partial<Row>)=>setRows(old=>old.map(r=>r.key===key?{...r,...change}:r));
 const move=(index:number,by:number)=>setRows(old=>{const next=[...old];const [row]=next.splice(index,1);next.splice(Math.max(0,Math.min(next.length,index+by)),0,row);return next;});
 const row=rows.find(r=>r.key===current)??rows[0];
 return <section className="tve-panel tve-finish" data-tve-finish aria-label={t('studio.tve.finish.title')}>
  <h3>{t('studio.tve.finish.title')}</h3>
  <p className="field-help">{t('studio.tve.finish.help')}</p>
  <div className="tve-finish-add">
   <button type="button" className="wb-dock-action" data-tve-finish-add disabled={!native||running||!picked?.path||picked.media!=='video'||rows.length>=MAX_CLIPS} title={t('studio.tve.finish.addHint')} onClick={()=>picked&&add([picked])}>{t('studio.tve.finish.add')}</button>
   {rows.length>0&&<button type="button" className="wb-dock-action" data-tve-finish-clear disabled={running} onClick={()=>{setRows([]);setCurrent('');}}>{t('studio.tve.finish.clear')}</button>}
  </div>
  {!rows.length?<p className="field-help">{t('studio.tve.finish.empty')}</p>:
  <ol className="tve-finish-clips" aria-label={t('studio.tve.finish.clips')}>
   {rows.map((r,i)=><li key={r.key} data-tve-finish-clip={r.name} aria-current={r===row||undefined}>
    <button type="button" className="tve-finish-name" title={r.path} onClick={()=>setCurrent(r.key)}>{i+1}. {r.name}</button>
    {r.error?<span className="error-message" role="alert">{t('studio.tve.finish.clipError',{error:r.error})}</span>:!r.info?<span className="field-help" role="status">{t('studio.tve.finish.inspecting')}</span>:<>
     <label className="tve-finish-time">{t('studio.tve.finish.start')}<input type="number" min={0} max={r.info.seconds} step={0.01} value={r.start} disabled={running} onChange={e=>patch(r.key,{start:Math.max(0,Math.min(Number(e.target.value)||0,r.end-0.05))})}/></label>
     <label className="tve-finish-time">{t('studio.tve.finish.end')}<input type="number" min={0} max={r.info.seconds} step={0.01} value={r.end} disabled={running} onChange={e=>patch(r.key,{end:Math.min(round(r.info!.seconds),Math.max(Number(e.target.value)||0,r.start+0.05))})}/></label>
     <span className="field-help">{clock(r.end-r.start)} / {clock(r.info.seconds)}</span>
     <label className="tve-finish-sound" title={r.info.hasAudio?undefined:t('studio.tve.finish.noSound')}><input type="checkbox" checked={r.audio&&r.info.hasAudio} disabled={running||!r.info.hasAudio} onChange={e=>patch(r.key,{audio:e.target.checked})}/>{t('studio.tve.finish.sound')}</label>
    </>}
    <span className="tve-finish-order">
     <button type="button" aria-label={t('studio.tve.finish.up',{name:r.name})} disabled={running||i===0} onClick={()=>move(i,-1)}>↑</button>
     <button type="button" aria-label={t('studio.tve.finish.down',{name:r.name})} disabled={running||i===rows.length-1} onClick={()=>move(i,1)}>↓</button>
     <button type="button" aria-label={t('studio.tve.finish.remove',{name:r.name})} disabled={running} onClick={()=>setRows(old=>old.filter(x=>x.key!==r.key))}>×</button>
    </span>
   </li>)}
  </ol>}
  {row?.info&&<div className="tve-finish-trim">
   <TrimStrip path={row.path} name={row.name} duration={row.info.seconds} fps={rateOf(row.info.fpsNumerator,row.info.fpsDenominator)} start={row.start} end={row.end} onChange={p=>patch(row.key,{start:round(p.trimStart),end:round(Math.min(p.trimEnd,row.info!.seconds))})}/>
   <TrimmedPreview row={row} disabled={running} onTrim={change=>patch(row.key,change)}/>
  </div>}
  <FinishOutput clips={clips} previewIndex={row?Math.max(0,rows.indexOf(row)):0} onRunning={setRunning}/>
 </section>;
}

/** Finish's output half (PLAN P-09b2b): watermark, quality, verdict, explicit export with progress/Stop and the finished job's
 * actions. `clips` null = not ready. Shared by the Finish clip list and the TVE processing queue. */
export function FinishOutput({clips,previewIndex=0,onRunning}:{clips:FinishClip[]|null;previewIndex?:number;onRunning?:(running:boolean)=>void}){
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
   {running&&<button type="button" className="wb-dock-action" data-tve-finish-stop onClick={()=>void cancelFinish(job!.id)}>{t('studio.tve.finish.stop')}</button>}
   {job&&<progress max={1} value={job.progress} aria-label={t('studio.tve.finish.progress')}/>}
  </div>
  {job&&<p className={job.state==='failed'?'error-message':'field-help'} role={job.state==='failed'?'alert':'status'} data-tve-finish-state={job.state}>
   {job.state==='running'?t('studio.tve.finish.running',{percent:Math.round(job.progress*100)})
    :job.state==='succeeded'?t('studio.tve.finish.done',{path:job.path??''})
    :job.state==='cancelled'?t('studio.tve.finish.cancelled'):t('studio.tve.finish.failed',{error:say(job.error??'')})}
   {job.state==='succeeded'&&job.path&&<> <button type="button" className="wb-dock-action" onClick={()=>void invoke('native_media_reveal',{path:job.path}).catch(e=>setError(say(e)))}>{t('media.reveal')}</button> <button type="button" className="wb-dock-action" data-tve-finish-release title={t('studio.tve.finish.recordReleaseHint')} onClick={()=>openRelease(job.path!)}>{t('studio.tve.finish.recordRelease')}</button></>}
  </p>}
  {error&&<p className="error-message" role="alert">{error}</p>}
 </>;
}
