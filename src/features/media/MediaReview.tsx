import { useEffect, useRef, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { ImageViewer } from '../studio/ImageViewer';
import { GenerationMetadata } from '../studio/GenerationMetadata';
import { IndexDetails } from './MediaIndex';
import type { MediaRoots } from './MediaLibrary';
import { listTrash, normalizedMediaPath, relocatedMediaItem, restoreTrash, sameMediaPath, starMedia, trashMedia, type MediaItem, type MediaRelocation } from '../../lib/media';
import { getIndexItems, INDEX_CHANGED, setIndexItems, type IndexItem } from '../../lib/mediaIndex';
import { isBoolean, usePref } from '../../lib/preferences';

const under=(path:string|undefined,root?:string)=>!!path&&!!root&&(normalizedMediaPath(path)===normalizedMediaPath(root)||normalizedMediaPath(path).startsWith(normalizedMediaPath(root)+'/'));
const UNDO_LIMIT=50;
type Undo=
 {kind:'index';path:string;rating?:number;review?:''|'keep'}|
 {kind:'star';path:string;from:string;unstar:boolean}|
 {kind:'trash';path:string;item:MediaItem;at:number};
/** Typing in a field (tags, notes) keeps its keys; the review keys only act on the viewer itself. */
const typing=(target:EventTarget|null)=>target instanceof Element&&!!target.closest('input, textarea, select, [contenteditable]:not([contenteditable="false"])');

/**
 * Full-window review over a list of files (Library → Media's current view or its selection), built on the shared viewer:
 * Enter keeps and moves on, Delete moves the file to the OS trash, F stars/unstars, 1–5 rate (0 clears), Z undoes the
 * last of these, ←/→ step, Esc closes. Loop, Sound, Videos only and Info are remembered toggles (all off by default).
 * Nothing happens without a key press or click; trash never falls back to permanent deletion.
 */
export function MediaReview({items,start=0,roots,onClose}:{items:MediaItem[];start?:number;roots:MediaRoots;onClose:(last:MediaItem|null)=>void}){
 const {t}=useI18n();
 const native=isTauri();
 const [list,setList]=useState(items);
 const [loop,setLoop]=usePref('media.review.loop',false,isBoolean);
 const [sound,setSound]=usePref('media.review.sound',false,isBoolean);
 const [videosOnly,setVideosOnly]=usePref('media.review.videosOnly',false,isBoolean);
 const [info,setInfo]=usePref('media.review.info',false,isBoolean);
 // Play through (PLAN L-07 F2): at a video's end go to the next file; Loop wins (a looping video never ends). Off by default.
 const [through,setThrough]=usePref('media.review.playThrough',false,isBoolean);
 const shown=videosOnly?list.filter(i=>i.media==='video'):list;
 const [path,setPath]=useState(()=>items[Math.min(Math.max(0,start),items.length-1)]?.path??items[0]?.src);
 const keyOf=(i:MediaItem)=>i.path??i.src;
 const found=shown.findIndex(i=>keyOf(i)===path);
 const index=found<0?0:found;
 const current:MediaItem|undefined=shown[index];
 const [data,setData]=useState<IndexItem|null>(null);
 const [note,setNote]=useState<{text:string;error:boolean}|null>(null);
 const [busy,setBusy]=useState(false);
 const undo=useRef<Undo[]>([]);
 const [undoCount,setUndoCount]=useState(0);
 const [revision,setRevision]=useState(0);
 useEffect(()=>{const bump=()=>setRevision(r=>r+1);window.addEventListener(INDEX_CHANGED,bump);return()=>window.removeEventListener(INDEX_CHANGED,bump);},[]);
 const push=(entry:Undo)=>{undo.current=[...undo.current.slice(-(UNDO_LIMIT-1)),entry];setUndoCount(undo.current.length);};
 const go=(item:MediaItem|undefined)=>{if(item)setPath(keyOf(item));};
 const next=()=>go(shown[index+1]);
 const prev=()=>go(shown[index-1]);
 // Index data of the shown file (rating and review state in the toolbar).
 useEffect(()=>{
  setData(null);if(!native||!current?.path)return;
  let alive=true;
  getIndexItems([current.path]).then(([item])=>{if(alive)setData(item);},()=>{});
  return()=>{alive=false;};
 },[native,current?.path,revision]);
 // Stars and moves made anywhere (the viewer's own star button too) keep the list pointing at the files.
 useEffect(()=>{
  const moved=(event:Event)=>{const move=(event as CustomEvent<MediaRelocation>).detail;setList(old=>old.map(i=>relocatedMediaItem(i,move)));setPath(p=>sameMediaPath(p,move.oldPath)?move.path:p);};
  window.addEventListener('deas-media-relocated',moved);return()=>window.removeEventListener('deas-media-relocated',moved);
 },[]);
 const owned=(item:MediaItem)=>native&&!!item.path&&under(item.path,roots.output)&&!under(item.path,roots.input);
 const deletable=(item:MediaItem)=>native&&!!item.path&&(under(item.path,roots.output)||under(item.path,roots.input));
 const run=async(action:()=>Promise<void>)=>{
  if(busy)return;setBusy(true);setNote(null);
  try{await action();}catch(e){setNote({text:String(e),error:true});}
  finally{setBusy(false);}
 };
 const indexChange=(item:MediaItem,change:{rating?:number;review?:''|'keep'},advance=false)=>run(async()=>{
  if(!item.path)return;
  const [before]=await getIndexItems([item.path]);
  const [after]=await setIndexItems({paths:[item.path],...change});
  push({kind:'index',path:item.path,...(change.rating!==undefined?{rating:before.rating??0}:{}),...(change.review!==undefined?{review:before.review==='keep'?'keep':''}:{})});
  setData(after);
  if(advance)next();
 });
 const star=(item:MediaItem)=>run(async()=>{
  if(!owned(item)){setNote({text:t('media.review.starOwned'),error:true});return;}
  const unstar=under(item.path,roots.output&&roots.output.replace(/[\\/]+$/,'')+'/starred');
  const moved=await starMedia(item.path!,unstar);
  push({kind:'star',path:moved.path,from:item.path!,unstar:!unstar});
  setNote({text:t(unstar?'media.review.unstarred':'media.review.starred'),error:false});
 });
 const trash=(item:MediaItem)=>run(async()=>{
  if(!deletable(item)){setNote({text:t('media.delete.owned'),error:true});return;}
  const report=await trashMedia([item.path!]);
  if(report.trashed.length){
   const at=list.findIndex(i=>i.path===item.path);
   const following=shown[index+1]??shown[index-1];
   setList(old=>old.filter(i=>i.path!==item.path));
   push({kind:'trash',path:item.path!,item,at});
   if(following)setPath(keyOf(following));
   setNote({text:t('media.review.trashed',{name:item.name}),error:false});
  }else if(report.unavailable.length)setNote({text:t('media.review.noTrash'),error:true});
  else setNote({text:[t('media.delete.failed',{count:1}),...report.errors].join('\n'),error:true});
 });
 const revert=()=>run(async()=>{
  const last=undo.current.at(-1);
  if(!last){setNote({text:t('media.review.nothingToUndo'),error:false});return;}
  if(last.kind==='index'){
   await setIndexItems({paths:[last.path],...(last.rating!==undefined?{rating:last.rating}:{}),...(last.review!==undefined?{review:last.review}:{})});
   setPath(last.path);
  }else if(last.kind==='star'){
   const moved=await starMedia(last.path,last.unstar);setPath(moved.path);
  }else{
   const trashed=await listTrash();
   // Only the system can restore this file: its own steps go too (a star gave it another path), the steps of other files stay.
   if(!trashed.supported){
    let at=normalizedMediaPath(last.path);const kept:Undo[]=[];
    for(const step of undo.current.slice(0,-1).reverse()){if(normalizedMediaPath(step.path)!==at)kept.unshift(step);else if(step.kind==='star')at=normalizedMediaPath(step.from);}
    undo.current=kept;setUndoCount(kept.length);setNote({text:t('media.review.restoreOs'),error:true});return;
   }
   const entry=trashed.entries.filter(e=>normalizedMediaPath(e.original)===normalizedMediaPath(last.path)).sort((a,b)=>b.deleted.localeCompare(a.deleted))[0];
   if(!entry)throw new Error(t('media.review.restoreMissing',{name:last.item.name}));
   const report=await restoreTrash([entry.id]);
   if(!report.restored.length)throw new Error(report.errors.join('\n')||t('media.review.restoreMissing',{name:last.item.name}));
   setList(old=>{const copy=[...old];copy.splice(Math.min(Math.max(0,last.at),copy.length),0,last.item);return copy;});
   setPath(last.path);
  }
  undo.current=undo.current.slice(0,-1);setUndoCount(undo.current.length);
  setNote({text:t('media.review.undone'),error:false});
 });
 const keys=useRef<(e:KeyboardEvent)=>void>(()=>{});
 keys.current=(e:KeyboardEvent)=>{
  if(typing(e.target)||e.altKey||e.metaKey||(e.ctrlKey&&e.key.toLowerCase()!=='z'))return;
  const key=e.key.length===1?e.key.toLowerCase():e.key;
  const act=(fn:()=>void)=>{e.preventDefault();e.stopPropagation();fn();};
  if(key==='z'&&native){act(()=>void revert());return;}
  if(!current){if(key==='Escape')act(()=>onClose(null));return;}
  if(key==='Enter')act(()=>void indexChange(current,{review:'keep'},true));
  else if(key==='Delete')act(()=>void trash(current));
  else if(key==='f')act(()=>void star(current));
  else if(/^[0-5]$/.test(key))act(()=>void indexChange(current,{rating:Number(key)}));
  else if(key==='i')act(()=>setInfo(v=>!v));
  else if(key==='l')act(()=>setLoop(v=>!v));
  else if(key==='m')act(()=>setSound(v=>!v));
  else if(key==='v')act(()=>setVideosOnly(v=>!v));
 };
 // Capture phase: Enter must not also press the focused toolbar button (the viewer focuses ✕).
 useEffect(()=>{const key=(e:KeyboardEvent)=>keys.current(e);window.addEventListener('keydown',key,true);return()=>window.removeEventListener('keydown',key,true);},[]);
 const close=()=>onClose(current??null);
 if(!current)return <div className="wb-viewer media-review media-review-empty" role="dialog" aria-modal="true" aria-label={t('media.review.title')}>
  <div className="wb-viewer-tools"><span className="wb-viewer-name">{t(videosOnly?'media.review.noVideos':'media.review.empty')}</span>
   {note&&<span className={note.error?'media-error':'media-help'} role={note.error?'alert':'status'}>{note.text}</span>}
   {videosOnly&&<button type="button" onClick={()=>setVideosOnly(false)}>{t('media.review.videosOnly')}</button>}
   {native&&<button type="button" data-review-undo disabled={busy||!undoCount} title={t('media.review.undoHint')} onClick={()=>void revert()}>{t('media.review.undo')}</button>}
   <button type="button" autoFocus aria-label={t('studio.run.close')} onClick={close}>✕</button></div></div>;
 const toggle=(on:boolean,set:(v:boolean)=>void,label:string,hint:string,data:string)=><button type="button" data-review-toggle={data} aria-pressed={on} title={hint} onClick={()=>set(!on)}>{label}</button>;
 const rating=data?.rating??0;
 return <ImageViewer className="media-review" src={current.src} alt={current.name} item={current} label={t('media.review.title')}
  position={{index,total:shown.length}} onPrev={index>0?prev:undefined} onNext={index<shown.length-1?next:undefined} onClose={close}
  video={{loop,muted:!sound,autoPlay:true,onEnded:through&&!loop&&index<shown.length-1?next:undefined}}
  tools={<span className="media-review-tools" role="group" aria-label={t('media.review.controls')}>
   {native&&current.path&&<span className="media-review-state" data-review-state aria-live="polite">{rating?'★'.repeat(rating):t('media.index.unrated')}{data?.review==='keep'&&<> · {t('media.review.kept')}</>}</span>}
   {toggle(loop,setLoop,t('media.review.loop'),t('media.review.loopHint'),'loop')}
   {toggle(through,setThrough,t('media.review.playThrough'),t('media.review.playThroughHint'),'through')}
   {toggle(sound,setSound,t('media.review.sound'),t('media.review.soundHint'),'sound')}
   {toggle(videosOnly,setVideosOnly,t('media.review.videosOnly'),t('media.review.videosOnlyHint'),'videos')}
   {toggle(info,setInfo,t('media.review.info'),t('media.review.infoHint'),'info')}
   {native&&<button type="button" data-review-keep disabled={busy||!current.path} title={t('media.review.keepHint')} onClick={()=>void indexChange(current,{review:'keep'},true)}>{t('media.review.keep')}</button>}
   {native&&<button type="button" data-review-trash disabled={busy||!deletable(current)} title={deletable(current)?t('media.review.trashHint'):t('media.delete.owned')} onClick={()=>void trash(current)}>{t('media.review.trash')}</button>}
   {native&&<button type="button" data-review-undo disabled={busy||!undoCount} title={t('media.review.undoHint')} onClick={()=>void revert()}>{t('media.review.undo')}</button>}
   {note&&<span className={note.error?'media-error':'media-help'} role={note.error?'alert':'status'}>{note.text}</span>}
  </span>}
  aside={info?<div className="media-review-info" data-review-info>
   <p className="media-help">{t('media.review.keys')}</p>
   {native&&current.path&&<IndexDetails key={current.path} path={current.path}/>}
   <GenerationMetadata job={null} media={current}/>
  </div>:undefined}/>;
}
