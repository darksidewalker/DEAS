import { useEffect, useImperativeHandle, useRef, useState, type RefObject, type CSSProperties, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { webHost } from '../../lib/host';
import { useFrameStepKeys } from '../../lib/frameStep';
import { FrameStepButtons } from './WebFrameVideo';
import './nativeVideo.css';

export const nativeVideo = () => !webHost && isTauri() && /Linux/.test(navigator.userAgent);
export type VideoSource = {previewJobId:string;previewRevision:number} | {path:string} | {baseUrl:string;filename:string;subfolder:string;type:string};
export type NativeVideoStatus = {position:number;duration:number;width:number;height:number;paused:boolean;muted:boolean;volume:number;ended?:boolean;error?:string;
 /** Comparison only: the divider/mix as last changed (also by dragging on the picture) and the zoom. */
 compare?:{amount:number;zoom:number};
 /** Frames per second and the shown frame number (0-based) when the player knows them. */
 fps?:number;frame?:number};
export type NativeVideoControl = {seek:(seconds:number)=>void;setRate:(rate:number)=>void;pause:()=>void;play:()=>void;playCrop:(start:number,end:number)=>void;
 /** Pause and move by whole frames (negative = back). */
 step:(frames:number)=>void;setVolume:(volume:number)=>void};
export type CompareMode='side'|'wipe'|'blend'|'difference';
/** A second local video (B) on the same clock as the source (A), PLAN R-01. */
export type NativeCompare={path:string;mode:CompareMode;amount:number;/** Raise to fit the picture again. */fit:number;sound:'a'|'b'|'off'};
const clock=(seconds:number)=>{const whole=Math.max(0,Math.floor(seconds));return `${Math.floor(whole/60)}:${String(whole%60).padStart(2,'0')}`;};
const initial:NativeVideoStatus={position:0,duration:0,width:0,height:0,paused:true,muted:false,volume:100};
/**
 * WebKitGTK's overlay scrollbar takes no layout width but answers `elementFromPoint` with its scroll container. A player that is
 * whole inside that container and only has the bar on its edge is not covered: without this it stays hidden (black) and paused.
 */
function onScrollbar(el:HTMLElement,r:DOMRect,hit:Element|null,x:number,y:number) {
 let box=el.parentElement;
 while(box&&!(/auto|scroll/.test(getComputedStyle(box).overflow)&&(box.scrollHeight>box.clientHeight||box.scrollWidth>box.clientWidth)))box=box.parentElement;
 if(!box||hit!==box)return false;
 const b=box.getBoundingClientRect();
 return r.left>=b.left&&r.top>=b.top&&r.right<=b.right&&r.bottom<=b.bottom&&(x>=b.right-SCROLLBAR||x<=b.left+SCROLLBAR||y>=b.bottom-SCROLLBAR);
}
/** Widest strip an overlay scrollbar answers for, in CSS pixels (measured in WebKitGTK: 21). */
const SCROLLBAR=24;

export function NativeVideo({source,label,active=true,autoPlay=false,loop=false,onSize,onStatus,controlRef,muted,startMuted=false,audioOnly=false,controls,resume,onTogglePlayback,frameStep=false,compare}:{source:VideoSource;label:string;active?:boolean;autoPlay?:boolean;loop?:boolean;onSize?:(w:number,h:number)=>void;onStatus?:(status:NativeVideoStatus)=>void;controlRef?:RefObject<NativeVideoControl|null>;muted?:boolean;audioOnly?:boolean;controls?:ReactNode;resume?:number;onTogglePlayback?:()=>void;
 /** Silent when it opens, but the person can unmute; `muted` holds the sound off. */
 startMuted?:boolean;
 /** Frame-step buttons, frame counter and the `,`/`.`/Shift+←/→ keys (PLAN L-07 F1). */
 frameStep?:boolean;compare?:NativeCompare}) {
 const {t}=useI18n();
 const surface=useRef<HTMLDivElement>(null),size=useRef(onSize);size.current=onSize;
 const report=useRef(onStatus);report.current=onStatus;
 const modes=useRef({muted:muted??startMuted,audioOnly});modes.current={muted:muted??startMuted,audioOnly};
 const resumeRef=useRef(resume);resumeRef.current=resume;
 const owner=useRef('');
 const root=useRef<HTMLDivElement>(null);
 const [id,setId]=useState(''),[error,setError]=useState(''),[status,setStatus]=useState<NativeVideoStatus>(initial),[maximized,setMaximized]=useState(false);
 const sourceKey=JSON.stringify(source),comparePath=compare?.path;
 useEffect(()=>{
  setId('');setError('');setStatus(initial);
  if(!active)return;
  const token=crypto.randomUUID();owner.current=token;
  let disposed=false,ready=false,busy=false,last='',lastSize='';
  const close=()=>invoke('native_video_update',{id:token,action:{kind:'close'}}).catch(()=>{});
  const update=async()=>{
   if(!ready||disposed||busy||!surface.current)return;
   busy=true;
   try {
    const el=modes.current.audioOnly?surface.current.parentElement!:surface.current,r=el.getBoundingClientRect();
    // shortcut: hide clipped/occluded surfaces rather than paint native pixels over web controls.
    // Floating panels (role=dialog, non-modal) can cover an edge without hitting the five probe points below.
    const overlaps=(o:Element)=>{const b=o.getBoundingClientRect();return b.width>0&&b.height>0&&b.left<r.right&&b.right>r.left&&b.top<r.bottom&&b.bottom>r.top;};
    const visible=r.width>0&&r.height>0&&r.left>=0&&r.top>=0&&r.right<=innerWidth&&r.bottom<=innerHeight&&
     !document.hidden&&Array.from(document.querySelectorAll('dialog[open], [aria-modal="true"]')).every(modal=>modal.contains(el))&&
     Array.from(document.querySelectorAll('[role="dialog"]')).every(panel=>panel.contains(el)||!overlaps(panel))&&
     [[r.left+1,r.top+1],[r.right-1,r.top+1],[r.left+1,r.bottom-1],[r.right-1,r.bottom-1],[r.left+r.width/2,r.top+r.height/2]].every(([x,y])=>{const hit=document.elementFromPoint(x,y);return el.contains(hit)||onScrollbar(el,r,hit,x,y);});
    const bounds={x:Math.max(0,Math.round(r.left)),y:Math.max(0,Math.round(r.top)),width:Math.round(r.width),height:Math.round(r.height),visible,...(modes.current.audioOnly?{audioOnly:true}:{})};
    const key=JSON.stringify(bounds);
    if(key!==last){await invoke('native_video_update',{id:token,action:{kind:'bounds',...bounds}});last=key;}
    if(disposed)return;
    const next=await invoke<NativeVideoStatus>('native_video_update',{id:token,action:{kind:'status'}});
    if(!disposed){
     setStatus(next);if(next.error)setError(next.error);
     const dimensions=`${next.width}/${next.height}`;
     if(next.width>0&&next.height>0&&dimensions!==lastSize){lastSize=dimensions;size.current?.(next.width,next.height);}
    }
   } catch(e){if(!disposed){setError(String(e));ready=false;void close();}} finally {busy=false;}
  };
  void invoke('native_video_open',{id:token,source:JSON.parse(sourceKey),autoPlay,repeat:loop,muted:modes.current.muted,...(comparePath?{compare:comparePath}:{})}).then(()=>{
   if(disposed){void close();return;}
   ready=true;setId(token);
   // Growing previews reopen per revision; resume keeps the watched position (one seek per open).
   const from=resumeRef.current;
   if(from&&Number.isFinite(from)&&from>0)void invoke('native_video_update',{id:token,action:{kind:'seek',seconds:from}}).catch(()=>{});
   void update();
  }).catch(e=>{if(!disposed)setError(String(e));});
  const timer=window.setInterval(()=>void update(),150);
  const refresh=()=>void update();
  window.addEventListener('resize',refresh);document.addEventListener('visibilitychange',refresh);
  const observer=new MutationObserver(refresh);observer.observe(document.body,{attributes:true,attributeFilter:["hidden","open","aria-modal","class","style"],childList:true,subtree:true});
  return ()=>{disposed=true;owner.current='';clearInterval(timer);observer.disconnect();window.removeEventListener('resize',refresh);document.removeEventListener('visibilitychange',refresh);void close();};
 },[sourceKey,active,autoPlay,loop,comparePath]);
 const control=(action:object)=>{const token=id;if(token&&active)void invoke('native_video_update',{id:token,action}).catch(e=>{if(owner.current===token)setError(String(e));});};
 useImperativeHandle(controlRef,()=>({seek:seconds=>control({kind:'seek',seconds}),setRate:rate=>control({kind:'rate',rate}),pause:()=>control({kind:'pause',paused:true}),play:()=>control({kind:'pause',paused:false}),playCrop:(start,end)=>control({kind:'crop',start,end}),step:frames=>control({kind:'step',frames}),setVolume:volume=>control({kind:'volume',volume})}));
 const shownCompare=useRef({mode:'',fit:0,amount:-1});
 useEffect(()=>{shownCompare.current={mode:'',fit:compare?.fit??0,amount:-1};},[id]); // eslint-disable-line react-hooks/exhaustive-deps
 if(status.compare)shownCompare.current.amount=status.compare.amount;
 useEffect(()=>{
  if(!compare||!id)return;
  const shown=shownCompare.current,fit=compare.fit!==shown.fit;
  // A divider dragged on the picture comes back through the status: do not send that position a second time.
  if(!fit&&shown.mode===compare.mode&&Math.abs(shown.amount-compare.amount)<1e-6)return;
  shownCompare.current={mode:compare.mode,fit:compare.fit,amount:compare.amount};
  control({kind:'compare',mode:compare.mode,amount:compare.amount,...(fit?{fit:true}:{})});
 },[id,compare?.mode,compare?.amount,compare?.fit]); // eslint-disable-line react-hooks/exhaustive-deps
 useEffect(()=>{if(compare&&id)control({kind:'sound',from:compare.sound});},[id,compare?.sound]); // eslint-disable-line react-hooks/exhaustive-deps
 useEffect(()=>{if(muted!==undefined)control({kind:'mute',muted});},[id,active,muted]);
 useEffect(()=>{report.current?.({...status,muted:muted===true||status.muted,...(error?{error}:{})});},[status,error,muted]);
 const enabled=!!id&&active&&!error;
 const position=Math.max(0,Math.min(status.position,status.duration)),volume=Math.max(0,Math.min(status.volume,100));
 const time=`${clock(position)} / ${clock(status.duration)}`;
 const fill=(percent:number)=>({'--progress':`${percent}%`} as CSSProperties);
 const silent=muted===true||status.muted;
 const stepping=frameStep&&!audioOnly;
 useFrameStepKeys(root,stepping&&enabled,frames=>control({kind:'step',frames}));
 const frameText=stepping&&status.fps?t('studio.video.frame',{frame:String((status.frame??0)+1)}):'';
 useEffect(()=>{if(!maximized)return;const key=(e:KeyboardEvent)=>{if(e.key==='Escape')setMaximized(false);};document.addEventListener('keydown',key);return ()=>document.removeEventListener('keydown',key);},[maximized]);
 // Maximizing moves the same player into a full-window layer: the surface ref follows, the native player is not reopened.
 const player=<div ref={root} className="native-video" data-native-video data-audio-only={audioOnly||undefined} data-maximized={maximized||undefined} role="group" aria-label={label}>
  <div ref={surface} className="native-video-surface" style={{display:audioOnly?'none':undefined,aspectRatio:status.width&&status.height?`${status.width}/${status.height}`:'16/9'}} onClick={()=>{if(enabled){if(onTogglePlayback)onTogglePlayback();else control({kind:'pause',paused:!status.paused});}}}/>
  {error&&<p role="alert" className="error-message">{t('studio.video.error')} {error}</p>}
  {controls??<div className="native-video-controls">
   <button type="button" disabled={!enabled} title={t(status.paused?'studio.video.play':'studio.video.pause')} aria-label={t(status.paused?'studio.video.play':'studio.video.pause')} onClick={()=>control({kind:'pause',paused:!status.paused})}><svg viewBox="0 0 24 24" aria-hidden="true">{status.paused?<path d="m8 5 11 7-11 7Z" fill="currentColor" stroke="none"/>:<path d="M8 5v14M16 5v14" strokeWidth="4"/>}</svg></button>
   {stepping&&<FrameStepButtons enabled={enabled&&!!status.fps} onStep={frames=>control({kind:'step',frames})}/>}
   <input className="native-video-seek" type="range" aria-label={t('studio.video.seek')} aria-valuetext={time} min={0} max={status.duration||0} step="any" value={position} style={fill(status.duration?position/status.duration*100:0)} disabled={!enabled||!status.duration} onChange={e=>control({kind:'seek',seconds:Number(e.target.value)})}/>
   <span className="native-video-time">{time}</span>
   {frameText&&<span className="native-video-frame" data-frame-counter>{frameText}</span>}
   <button type="button" disabled={!enabled||muted===true} title={t(silent?'studio.video.unmute':'studio.video.mute')} aria-label={t(silent?'studio.video.unmute':'studio.video.mute')} aria-pressed={silent} onClick={()=>{if(muted!==true)control({kind:'mute',muted:!status.muted});}}><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M11 5 6 9H3v6h3l5 4Z"/>{silent?<path d="m16 9 5 6m0-6-5 6"/>:<path d="M15 8c3 2 3 6 0 8m3-11c5 4 5 10 0 14"/>}</svg></button>
   <input className="native-video-volume" type="range" aria-label={t('studio.video.volume')} aria-valuetext={`${Math.round(volume)}%`} min={0} max={100} value={volume} style={fill(volume)} disabled={!enabled} onChange={e=>control({kind:'volume',volume:Number(e.target.value)})}/>
   <span className="native-video-percent">{Math.round(volume)}%</span>
   {!audioOnly&&<button type="button" title={t(maximized?'studio.video.restore':'studio.video.maximize')} aria-label={t(maximized?'studio.video.restore':'studio.video.maximize')} aria-pressed={maximized} onClick={()=>setMaximized(m=>!m)}><svg viewBox="0 0 24 24" aria-hidden="true">{maximized?<path d="M9 4v5H4m11-5v5h5M9 20v-5H4m11 5v-5h5"/>:<path d="M4 9V4h5m6 0h5v5M4 15v5h5m6 0h5v-5"/>}</svg></button>}
  </div>}
 </div>;
 return maximized?createPortal(player,document.body):player;
}
