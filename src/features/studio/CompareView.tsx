import { useEffect, useImperativeHandle, useRef, useState, type RefObject } from 'react';
import { zoomAt, type View } from './imageEditor';
import { frameAt, stepVideoElement, useFrameStepKeys } from '../../lib/frameStep';
import { FrameStepButtons, frameRate } from './WebFrameVideo';
import type { CompareMode, NativeVideoControl, NativeVideoStatus } from './NativeVideo';

/** The host's own controls drive the pair (Compare videos, PLAN R-01): view, sound and transport as the native player has them. */
export interface ComparePair {mode:CompareMode;amount:number;onAmount:(amount:number)=>void;fit:number;sound:'a'|'b'|'off';volume:number;loop:boolean;/** Rate of the faster clip. */fps:number;/** Width / height of the larger clip; the other one is fitted into the same shape. */aspect:number;controlRef:RefObject<PairControl|null>;onStatus:(status:NativeVideoStatus)=>void}
export type PairControl=Pick<NativeVideoControl,'seek'|'play'|'pause'|'step'|'setVolume'>;

/** Original/edited slider compare. Both media share one zoom: wheel zooms at the cursor, middle-drag pans, double-click resets.
 *  The divider stays in screen space (clip on an untransformed wrapper), so it marks the same pixel of both at any zoom.
 *  video=true renders a synced pair: the bottom (original) drives playback; the muted copy follows whenever it drifts >60 ms.
 *  With `framePath` (the edited file, whose rate sets the step) both layers step frame by frame in lockstep (PLAN L-07 F2b):
 *  the bottom moves to the middle of the next frame and the top is set to the same time.
 *  With `pair` the longer clip drives, the shorter one waits on its last frame, and the built-in buttons make way for the host's. */
export function CompareView({original,originalAlt,edited,editedAlt,dividerLabel,playLabel,pauseLabel,video=false,onError,framePath,pair}:{original:string;originalAlt:string;edited:string;editedAlt:string;dividerLabel:string;playLabel?:string;pauseLabel?:string;video?:boolean;onError?:(e:React.SyntheticEvent<HTMLVideoElement>)=>void;framePath?:string;pair?:ComparePair}){
 const box=useRef<HTMLDivElement>(null);
 const bottom=useRef<HTMLVideoElement>(null),top=useRef<HTMLVideoElement>(null);
 const [ownDivide,setDivide]=useState(50);
 const divide=pair?pair.amount*100:ownDivide;
 const [playing,setPlaying]=useState(false);
 const sideRef=useRef(false);
 const [view,setView]=useState<View>({scale:1,x:0,y:0});
 const [fps,setFps]=useState(0);
 useEffect(()=>{if(pair){setFps(pair.fps);return;}let alive=true;setFps(0);if(video&&framePath)void frameRate(framePath).then(r=>{if(alive)setFps(r);});return()=>{alive=false;};},[video,framePath,pair?.fps]); // eslint-disable-line react-hooks/exhaustive-deps
 // The clip that sets the clock: the original, or the longer one of a compared pair.
 const lead=()=>{const b=bottom.current,t=top.current;return pair&&b&&t&&t.duration>b.duration?t:b;};
 const other=()=>lead()===bottom.current?top.current:bottom.current;
 /** Where the following clip belongs: the lead's time, or its own last frame once it has ended. */
 const followTime=(at:number,f:HTMLVideoElement)=>pair&&Number.isFinite(f.duration)?Math.max(0,Math.min(at,f.duration-.5/(fps||24))):at;
 const step=(frames:number)=>{const b=lead(),t=other();if(!b||!stepVideoElement(b,frames,fps))return;t?.pause();if(t)t.currentTime=followTime(b.currentTime,t);setPlaying(false);report();};
 useFrameStepKeys(box,video&&fps>0,step);
 useEffect(()=>{
  const el=box.current;if(!el)return;
  const wheel=(e:WheelEvent)=>{e.preventDefault();const r=el.getBoundingClientRect();const pane=sideRef.current?r.width/2:r.width;setView(v=>{const next=zoomAt(v,{x:(e.clientX-r.left)%(pane||1),y:e.clientY-r.top},v.scale*Math.exp(-e.deltaY*.001));return next.scale<=1?{scale:1,x:0,y:0}:next;});};
  el.addEventListener('wheel',wheel,{passive:false});return()=>el.removeEventListener('wheel',wheel);
 },[]);
 const pan=(e:React.PointerEvent)=>{
  if(e.button!==1)return;e.preventDefault();
  const start={x:e.clientX,y:e.clientY},from=view;
  const move=(ev:PointerEvent)=>setView({...from,x:from.x+ev.clientX-start.x,y:from.y+ev.clientY-start.y});
  const stop=()=>{window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',stop);};
  window.addEventListener('pointermove',move);window.addEventListener('pointerup',stop);
 };
 const transform={transform:`translate(${view.x}px, ${view.y}px) scale(${view.scale})`};
 const sync=()=>{
  const b=lead(),t=other();if(!b||!t)return;
  const at=followTime(b.currentTime,t);
  if(Math.abs(at-t.currentTime)>.06)t.currentTime=at;
  if(!pair)return;
  // Only the leading clip repeats; the other one is brought back with it.
  b.loop=pair.loop;t.loop=false;
  if(b.paused||at<b.currentTime)t.pause();else if(t.paused)void t.play()?.catch(()=>{});
 };
 const toggle=()=>{const b=lead();if(!b)return;if(b.paused){void b.play()?.catch(()=>{});setPlaying(true);}else{b.pause();setPlaying(false);}};
 const zoom=useRef(1);zoom.current=view.scale;
 const report=()=>{
  const b=lead(),o=bottom.current,e=top.current;if(!pair||!b)return;
  const duration=Number.isFinite(b.duration)?b.duration:0,side=pair.mode==='side'?2:1;
  const width=Math.max(o?.videoWidth??0,e?.videoWidth??0)*side,height=Math.max(o?.videoHeight??0,e?.videoHeight??0);
  pair.onStatus({position:b.currentTime,duration,width,height,paused:b.paused,muted:pair.sound==='off',volume:pair.volume,ended:b.ended,fps,frame:frameAt(b.currentTime,fps),compare:{amount:pair.amount,zoom:zoom.current}});
 };
 const tick=useRef(()=>{});tick.current=()=>{sync();report();};
 useEffect(()=>{if(!pair)return;const timer=window.setInterval(()=>tick.current(),100);return()=>window.clearInterval(timer);},[!pair]); // eslint-disable-line react-hooks/exhaustive-deps
 useImperativeHandle(pair?.controlRef,():PairControl=>({
  play:()=>{const b=lead();if(b)void b.play()?.catch(()=>{});tick.current();},
  pause:()=>{lead()?.pause();tick.current();},
  seek:seconds=>{const b=lead();if(b)b.currentTime=Math.max(0,Math.min(seconds,Number.isFinite(b.duration)?b.duration:seconds));tick.current();},
  step,setVolume:()=>{/* the volume is a prop here */},
 }));
 const volume=pair?.volume;
 useEffect(()=>{if(volume!==undefined)for(const v of [bottom.current,top.current])if(v)v.volume=volume/100;},[volume]);
 useEffect(()=>{setView({scale:1,x:0,y:0});},[pair?.fit]);
 const mode=pair?.mode??'wipe';sideRef.current=mode==='side';
 const base=video
  ?<video ref={bottom} src={original} aria-label={originalAlt} muted={pair?.sound!=='a'} playsInline loop={!pair} preload="metadata" style={transform} onPlay={()=>setPlaying(true)} onPause={()=>setPlaying(false)} onTimeUpdate={sync} onError={onError}/>
  :<img src={original} alt={originalAlt} style={transform}/>;
 return <div ref={box} className="wb-compare" data-mode={pair?mode:undefined} data-zoom={view.scale.toFixed(2)} style={{'--divide':`${divide}%`,...(pair?{'--mix':pair.amount,'--gain':1+15*pair.amount,'--aspect':pair.aspect}:{})} as React.CSSProperties} onPointerDown={pan} onDoubleClick={()=>setView({scale:1,x:0,y:0})}>
  {pair?<div className="wb-compare-base">{base}</div>:base}
  <div className="wb-compare-top">{video
   ?<video ref={top} src={edited} aria-label={editedAlt} muted={pair?.sound!=='b'} playsInline loop={!pair} preload="metadata" style={transform} onError={onError}/>
   :<img src={edited} alt={editedAlt} style={transform}/>}</div>
  {video&&framePath&&!pair&&<div className="wb-compare-steps" onPointerDown={e=>e.stopPropagation()} onDoubleClick={e=>e.stopPropagation()}><FrameStepButtons enabled={fps>0} onStep={step}/></div>}
  {video&&!pair&&<button type="button" className="wb-compare-play" aria-pressed={playing} aria-label={playing?pauseLabel??'Pause':playLabel??'Play'} onClick={toggle}/>}
  {mode==='wipe'&&<input type="range" aria-label={dividerLabel} min={0} max={100} step={pair?'any':1} value={divide} onChange={e=>pair?pair.onAmount(Number(e.target.value)/100):setDivide(Number(e.target.value))}/>}
 </div>;
}
