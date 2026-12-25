import { useCallback, useEffect, useRef, useState } from 'react';
import { relocatedMediaItem, sameMediaSrc, type MediaItem, type MediaRelocation } from '../../lib/media';
import type { Size } from '../../lib/resolution';
import type { FramePeople, RefMod, VideoRef } from './ReferencesPanel';

/**
 * The pictures, clips and RefMods a draft refers to besides its main input, as one group: picture-prompt references, video references,
 * the last frame and the guide clip. Files that move or disappear are followed here, so no list can be forgotten.
 */
export function useReferenceDraft(media:MediaItem|null){
 // Prompt pictures share attachment UI; only ReVision uses a strength and vision model.
 const [imageRefs,setImageRefs]=useState<{item:MediaItem;strength:number}[]>([]);
 // RefMod rows for a picture edit (the Director's own reference lanes). Kept apart from the film's rows:
 // each arm counts its own references, and a still never borrows the video mode's bookkeeping.
 const [imageRefmods,setImageRefmods]=useState<RefMod[]>([]);
 const [lastFrame,setLastFrame]=useState<MediaItem|null>(null);
 const [sourceVideo,setSourceVideo]=useState<MediaItem|null>(null);
 const [sourceVideoSize,setSourceVideoSize]=useState<(Size&{src:string})|null>(null);
 // H3 Image → Video with the picked image as last frame only (L2VA): holds that image's src while it is both input and last frame.
 const [lastOnlySrc,setLastOnlySrc]=useState<string|null>(null);
 // shortcut: source URLs identify frame pictures; use asset revisions when same-path edits are supported.
 const [framePeople,setFramePeople]=useState<Record<string,FramePeople>>({});
 useEffect(()=>{setFramePeople(p=>Object.fromEntries(Object.entries(p).filter(([src])=>src===media?.src||src===lastFrame?.src)));},[media?.src,lastFrame?.src]);
 const [refs,setRefsState]=useState<VideoRef[]>([]);
 const setRefs=useCallback((value:React.SetStateAction<VideoRef[]>)=>setRefsState(current=>(typeof value==='function'?value(current):value).map(r=>r.uiKey?r:{...r,uiKey:crypto.randomUUID()})),[]);
 const [refmods,setRefmods]=useState<RefMod[]>([]);
 /** Drops everything a video draft refers to; the picture-prompt references stay. */
 const clearVideoInputs=useCallback(()=>{setSourceVideo(null);setLastFrame(null);setLastOnlySrc(null);setRefs([]);setRefmods([]);},[setRefs]);
 // The references of the session while a project is open. They never enter that project's runs, and return when it closes.
 const held=useRef<{imageRefs:typeof imageRefs;imageRefmods:RefMod[];lastFrame:MediaItem|null;sourceVideo:MediaItem|null;sourceVideoSize:typeof sourceVideoSize;lastOnlySrc:string|null;framePeople:typeof framePeople;refs:VideoRef[];refmods:RefMod[]}|null>(null);
 const holdReferences=()=>{
  held.current??={imageRefs,imageRefmods,lastFrame,sourceVideo,sourceVideoSize,lastOnlySrc,framePeople,refs,refmods};
  setImageRefs([]);setImageRefmods([]);setSourceVideoSize(null);setFramePeople({});clearVideoInputs();
 };
 const returnReferences=()=>{
  const saved=held.current;held.current=null;if(!saved)return;
  setImageRefs(saved.imageRefs);setImageRefmods(saved.imageRefmods);setLastFrame(saved.lastFrame);setSourceVideo(saved.sourceVideo);setSourceVideoSize(saved.sourceVideoSize);setLastOnlySrc(saved.lastOnlySrc);setFramePeople(saved.framePeople);setRefs(saved.refs);setRefmods(saved.refmods);
 };
 /** A file was moved or renamed; `oldSrc`/`newSrc` are its display URLs. */
 const relocateReferences=useCallback((move:MediaRelocation,oldSrc:string,newSrc:string)=>{
  const repair=(item:MediaItem|null)=>item?relocatedMediaItem(item,move):null;
  setLastFrame(repair);setSourceVideo(repair);
  setSourceVideoSize(value=>value&&sameMediaSrc(value.src,oldSrc)?{...value,src:newSrc}:value);
  setLastOnlySrc(value=>sameMediaSrc(value,oldSrc)?newSrc:value);
  setRefs(values=>values.map(ref=>({...ref,item:relocatedMediaItem(ref.item,move)})));
  setImageRefs(values=>values.map(ref=>({...ref,item:relocatedMediaItem(ref.item,move)})));
  setFramePeople(values=>{const old=Object.keys(values).find(src=>sameMediaSrc(src,oldSrc));if(!old||!values[old])return values;const next={...values,[newSrc]:values[old]};delete next[old];return next;});
  const kept=held.current;if(kept)held.current={...kept,lastFrame:repair(kept.lastFrame),sourceVideo:repair(kept.sourceVideo),lastOnlySrc:sameMediaSrc(kept.lastOnlySrc,oldSrc)?newSrc:kept.lastOnlySrc,
   refs:kept.refs.map(ref=>({...ref,item:relocatedMediaItem(ref.item,move)})),imageRefs:kept.imageRefs.map(ref=>({...ref,item:relocatedMediaItem(ref.item,move)}))};
 },[setRefs]);
 /** Files were deleted; `srcs` holds their display URLs. */
 const dropReferences=useCallback((missing:(item:MediaItem|null|undefined)=>boolean,srcs:ReadonlySet<string>)=>{
  const keep=(item:MediaItem|null)=>missing(item)?null:item;
  setLastFrame(keep);setSourceVideo(keep);
  setRefs(values=>values.filter(ref=>!missing(ref.item)));setImageRefs(values=>values.filter(ref=>!missing(ref.item)));
  setLastOnlySrc(value=>value&&srcs.has(value)?null:value);
  setSourceVideoSize(value=>value&&srcs.has(value.src)?null:value);
  const kept=held.current;if(kept)held.current={...kept,lastFrame:keep(kept.lastFrame),sourceVideo:keep(kept.sourceVideo),lastOnlySrc:kept.lastOnlySrc&&srcs.has(kept.lastOnlySrc)?null:kept.lastOnlySrc,
   refs:kept.refs.filter(ref=>!missing(ref.item)),imageRefs:kept.imageRefs.filter(ref=>!missing(ref.item))};
 },[setRefs]);
 return {imageRefs,setImageRefs,imageRefmods,setImageRefmods,lastFrame,setLastFrame,sourceVideo,setSourceVideo,sourceVideoSize,setSourceVideoSize,lastOnlySrc,setLastOnlySrc,framePeople,setFramePeople,refs,setRefs,refmods,setRefmods,clearVideoInputs,holdReferences,returnReferences,relocateReferences,dropReferences};
}
