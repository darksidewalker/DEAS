import { revealLabel } from '../../lib/host';
import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { useI18n } from '../../i18n/I18nProvider';
import { describeMedia, draggedItem, dragItem, dropCssPoint, MEDIA_DRAG, itemFromEntry, itemFromFile, listMedia, normalizedMediaPath as normalizedPath, pasteToInput, pastedPictures, type MediaEntry, type MediaItem, type MediaListing } from '../../lib/media';
import { isBoolean, usePref } from '../../lib/preferences';
import { usePrivacyBlur } from '../../lib/mediaBlur';
import { StarMediaButton } from './StarMediaButton';
import { MediaTileDrag } from './MediaTileDrag';
import { relocatedMediaItem, type MediaRelocation } from '../../lib/media';
import { createMediaFolder, deleteMedia, trashMedia, exportManyWithoutMetadata, moveMedia, renameMediaFolder, starMedia, type MediaDeletion } from '../../lib/media';
import { FolderNameDialog, MoveDialog, type FolderChoice } from './FolderDialogs';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import './media.css';
const depths=[1,2,3,4,5];
const isDepth=(v:unknown):v is number=>typeof v==='number'&&depths.includes(v);

const treeAnchor=(path:string)=>/^(?:\/|[A-Za-z]:[\\/])$/.test(path)?path:path.replace(/[\\/]+$/,'');
const underRoot=(path:string,root?:string)=>!!root&&(normalizedPath(path)===normalizedPath(root)||normalizedPath(path).startsWith(normalizedPath(root)+'/'));
// Session caches: same-folder refreshes paint instantly; thumbnails skip the IPC round trip.
const listings=new Map<string,MediaListing>();
const thumbs=new Map<string,string>();
const thumbKey=(entry:MediaEntry)=>`${entry.path}\0${entry.size}\0${entry.modified}`;
/** Scrubbing (opt-in via SCRUB_PREF): native_media_filmstrip answers one PNG of FILMSTRIP_FRAMES frames side by side; cached per thumbKey ('' = extraction failed, never retried). */
export const SCRUB_PREF='media.tiles.scrub';
export const FILMSTRIP_FRAMES=10;
const strips=new Map<string,string>();
const SCRUB_EVENT='deas:media-scrub';
/** The scrub preference shared by the toggle and every mounted tile: usePref alone is per instance, so a change is broadcast. */
export function useScrubPref(){
 const [scrub,setScrub]=usePref<boolean>(SCRUB_PREF,false,isBoolean);
 useEffect(()=>{const on=(e:Event)=>setScrub((e as CustomEvent<boolean>).detail===true);window.addEventListener(SCRUB_EVENT,on);return()=>window.removeEventListener(SCRUB_EVENT,on);},[setScrub]);
 const change=useCallback((next:boolean)=>{setScrub(next);window.dispatchEvent(new CustomEvent<boolean>(SCRUB_EVENT,{detail:next}));},[setScrub]);
 return [scrub,change] as const;
}
/** Index 0..FILMSTRIP_FRAMES-1 of the filmstrip frame under pointer x within a tile of `width`. */
export function scrubFrame(x:number,width:number):number{
 if(width<=0)return 0;
 return Math.min(FILMSTRIP_FRAMES-1,Math.max(0,Math.floor(x/width*FILMSTRIP_FRAMES)));
}
/** First frame only: an animated <img> tile keeps WebKitGTK's decoder threads busy and the window repainting for as long as it is shown. */
function Still({src}:{src:string}){
 const ref=useRef<HTMLCanvasElement>(null);
 useEffect(()=>{const img=new Image();img.onload=()=>{const c=ref.current,ctx=c?.getContext('2d');if(c&&ctx){c.width=img.naturalWidth;c.height=img.naturalHeight;ctx.drawImage(img,0,0);}};img.src=src;},[src]);
 return <canvas ref={ref} data-still aria-hidden="true"/>;
}
/** Image tile: asks the native side for its cached small PNG, falls back to the original file (its first frame for formats that may animate).
 *  Video tile: the first frame as a cached FFmpeg still (no <video> per tile); the ▶ glyph stays when extraction fails. Tiles only mount while visible. */
const isBusy=(e:unknown)=>/is busy; try again$/.test(String(e));
/** One native extraction. A full queue says nothing about the file: ask again while the tile is `wanted`, and
 *  never remember that answer (`undefined`). Any other failure is final and gives `failed`. */
async function extracted<T>(ask:()=>Promise<T>,failed:T,wanted:()=>boolean):Promise<T|undefined>{
 for(;;){
  try{return await ask();}catch(e){if(!isBusy(e))return failed;}
  if(wanted())await new Promise(resolve=>setTimeout(resolve,1000));
  if(!wanted())return undefined;
 }
}
const videoStill=(path:string,wanted:()=>boolean)=>extracted(()=>invoke<string>('native_media_reference_thumbnail',{path,seconds:0}).then(p=>typeof p==='string'?convertFileSrc(p):''),'',wanted);
export function Thumb({entry}:{entry:MediaEntry}){
 const video=entry.media==='video';
 const key=thumbKey(entry);
 const [src,setSrc]=useState(()=>thumbs.get(key)??'');
 const [scrub]=useScrubPref();
 // Scrub state: the cached strip URL and the frame under the pointer; both stay idle while the preference is off.
 const [strip,setStrip]=useState<string|null>(()=>strips.get(key)||null);
 const [frame,setFrame]=useState<number|null>(null);
 const stripBusy=useRef(false),mounted=useRef(true);
 useEffect(()=>()=>{mounted.current=false;},[]);
 useEffect(()=>{
  if(thumbs.has(key)){setSrc(thumbs.get(key)!);return;}
  let alive=true;
  const still:Promise<string|undefined>=video?videoStill(entry.path,()=>alive)
   :invoke<string>('native_media_thumbnail',{path:entry.path}).then(p=>typeof p==='string'?p:entry.path,()=>entry.path).then(p=>convertFileSrc(p)+(p===entry.path?`?v=${entry.size}-${entry.modified}`:''));
  void still.then(s=>{if(s===undefined)return;thumbs.set(key,s);if(alive)setSrc(s);});
  return()=>{alive=false;};
 },[key]); // eslint-disable-line react-hooks/exhaustive-deps
 const enterStrip=()=>{
  const cached=strips.get(key);
  if(cached!==undefined){setStrip(cached||null);return;}
  if(stripBusy.current)return; // one extraction per tile, however many enters arrive before it resolves
  stripBusy.current=true;
  void invoke<string>('native_media_filmstrip',{path:entry.path}).then(p=>convertFileSrc(p),e=>isBusy(e)?undefined:'').then(s=>{stripBusy.current=false;if(s===undefined)return;strips.set(key,s);if(mounted.current)setStrip(s||null);});
 };
 if(video)return src?<span className="media-video-still"{...(scrub?{onPointerEnter:enterStrip,onPointerMove:e=>{const r=e.currentTarget.getBoundingClientRect();setFrame(scrubFrame(e.clientX-r.left,r.width));},onPointerLeave:()=>setFrame(null)}:{})}><img src={src} alt="" draggable={false} loading="lazy" decoding="async"/>{scrub&&strip&&frame!==null&&<span className="media-scrub" data-scrub-frame={frame} aria-hidden="true" style={{backgroundImage:`url("${strip}")`,backgroundPosition:`${frame*100/(FILMSTRIP_FRAMES-1)}% 0`}}/>}<span className="media-video-badge" aria-hidden="true">▶</span></span>:<span className="media-glyph" aria-hidden="true">▶</span>;
 if(!src)return <span className="media-glyph" aria-hidden="true"/>;
 return src.startsWith(convertFileSrc(entry.path)+'?')&&/\.(webp|gif|apng)$/i.test(entry.name)?<Still src={src}/>:<img src={src} alt="" draggable={false} loading="lazy" decoding="async"/>;
}
/** Audio tile: a small waveform from native peaks (values 0..1); the ♪ glyph stays while loading, when the file has no audio track or when extraction fails. */
const waves=new Map<string,number[]>();
const WAVE_BUCKETS=48;
export function AudioWave({entry}:{entry:MediaEntry}){
 const key=thumbKey(entry);
 const [peaks,setPeaks]=useState<number[]>(()=>waves.get(key)??[]);
 useEffect(()=>{
  if(waves.has(key)){setPeaks(waves.get(key)!);return;}
  let alive=true;
  // A rejected or silent file caches [] so scrolling does not retry it every time the tile mounts.
  void extracted(()=>invoke<number[]>('native_media_audio_peaks',{path:entry.path,buckets:WAVE_BUCKETS}).then(p=>Array.isArray(p)?p:[]),[],()=>alive).then(p=>{if(!p)return;waves.set(key,p);if(alive)setPeaks(p);});
  return()=>{alive=false;};
 },[key]); // eslint-disable-line react-hooks/exhaustive-deps
 if(peaks.length)return <svg className="media-wave" data-wave viewBox={`0 0 ${peaks.length} 100`} preserveAspectRatio="none" aria-hidden="true">{peaks.map((p,i)=>{const h=Math.max(4,p*100);return <rect key={i} x={i+0.15} width={0.7} height={h} y={(100-h)/2}/>;})}</svg>;
 return <span className="media-glyph" aria-hidden="true">♪</span>;
}
/** First-frame still of a local video by path (queue rows); `fallback` while loading or when FFmpeg cannot read it. */
export function VideoStill({path,fallback}:{path:string;fallback:React.ReactNode}){
 const [src,setSrc]=useState(()=>thumbs.get(path)??'');
 useEffect(()=>{
  if(thumbs.has(path)){setSrc(thumbs.get(path)!);return;}
  let alive=true;
  void videoStill(path,()=>alive).then(s=>{if(s===undefined)return;thumbs.set(path,s);if(alive)setSrc(s);});
  return()=>{alive=false;};
 },[path]);
 return src?<img src={src} alt="" decoding="async"/>:<>{fallback}</>;
}
/** Renders only the tile rows in view plus two spare rows; unmeasured (jsdom, empty) renders everything. `folder` changes scroll back to the top. */
function Tiles<T>({items,render,folder,layout,...rest}:{items:T[];render:(item:T)=>React.ReactNode;folder:string;layout:MediaView}&React.HTMLAttributes<HTMLUListElement>){
 // The scroll box owns the height (flex); the padding spacers sit on the inner ul. Padding on a flex item cannot shrink, so the item grows to it and the ResizeObserver loops (flicker).
 const box=useRef<HTMLDivElement>(null);
 const [view,setView]=useState({top:0,height:0,cols:0,rowH:1});
 const measure=()=>{const el=box.current,li=el?.firstElementChild?.firstElementChild as HTMLElement|null;if(!el||!li?.offsetWidth)return;const gap=6;const next={top:el.scrollTop,height:el.clientHeight,cols:Math.max(1,Math.floor((el.clientWidth+gap)/(li.offsetWidth+gap))),rowH:li.offsetHeight+gap};setView(v=>v.top===next.top&&v.height===next.height&&v.cols===next.cols&&v.rowH===next.rowH?v:next);};
 useLayoutEffect(()=>{if(box.current)box.current.scrollTop=0;},[folder]);
 useLayoutEffect(()=>{measure();if(typeof ResizeObserver==='undefined'||!box.current)return;const ro=new ResizeObserver(measure);ro.observe(box.current);return()=>ro.disconnect();},[items.length,layout]); // another view changes tile size without resizing the box
 const rows=view.cols?Math.ceil(items.length/view.cols):0;
 const first=view.cols?Math.min(Math.max(0,rows-1),Math.max(0,Math.floor(view.top/view.rowH)-2)):0;
 const last=view.cols?Math.min(rows,Math.ceil((view.top+view.height)/view.rowH)+2):rows;
 return <div ref={box} className="media-scroll" onScroll={measure}><ul style={view.cols?{paddingTop:2+first*view.rowH,paddingBottom:4+(rows-last)*view.rowH}:undefined} {...rest}>{(view.cols?items.slice(first*view.cols,last*view.cols):items).map(render)}</ul></div>;
}
/** A small translucent card (thumbnail or glyph plus the file name) as the drag image: the opaque full-tile snapshot would hide the folder tree under the pointer. */
function startDragGhost(item:MediaItem):HTMLDivElement{
 const ghost=document.createElement('div');
 ghost.className='media-drag-ghost';ghost.setAttribute('aria-hidden','true');
 if(item.media==='image'){const img=document.createElement('img');img.src=item.src;img.alt='';ghost.appendChild(img);}
 else{const glyph=document.createElement('span');glyph.className='media-drag-glyph';glyph.textContent=item.media==='video'?'▶':'♪';ghost.appendChild(glyph);}
 const name=document.createElement('span');name.className='media-drag-name';name.textContent=item.name;ghost.appendChild(name);
 document.body.appendChild(ghost);
 return ghost;
}
/** Environment folders the backend reads from and writes to; shown as quick chips. */
export interface MediaRoots { input?: string; output?: string }
export type MediaSort='date'|'name'|'size'|'rating';
export const mediaViews=['tiles','thumbs','list'] as const;
export type MediaView=typeof mediaViews[number];
export const mediaTypes=['all','image','video','audio'] as const;
export type MediaType=typeof mediaTypes[number];
/** Extra right-click entry; `blocked` (a reason) shows it disabled with that reason. */
/** A right-click entry for a media file; Studio mirrors every entry as a button in the preview toolbar. */
export interface MediaAction { label:string; /** Secondary preview action, retained in the media context menu. */ more?:boolean; onClick:()=>void; blocked?:string; /** Tooltip while enabled. */ hint?:string; /** Picks the file as the run's input, so the preview omits its generic "Use as input". */ input?:boolean; /** Collects pictures (references): Media Analysis' frame picker may send every picked frame through it at once. */ many?:boolean }
export interface MediaLibraryProps { selected: MediaItem|null; onSelect: (item: MediaItem) => void; roots?: MediaRoots; /** Bump after a generation finished so an open output folder re-lists. */ outputRevision?: number; /** Case-insensitive name filter. */ filter?: string; /** Files by newest, name or largest; folders live in the navigator. */ sort?: MediaSort; /** Ratings by file path for the 'rating' sort (PLAN L-07 F4); unrated files sort last. */ ratings?: ReadonlyMap<string,number>; /** Tiles, large thumbnails or a name list. */ view?: MediaView; /** Only this media type (folders stay in the navigator). */ type?: MediaType; /** Badge per file path, e.g. a reference label. */ marks?: Map<string,string>; /** Feature entries for a file's right-click menu. */ actions?: (item:MediaItem)=>MediaAction[]; /** Search results shown instead of the folder's files (folder tree and selection stay). */ indexed?: MediaEntry[]|null; /** The folder now listed. */ onFolder?: (path:string)=>void; /** The files shown now, in display order (review over the current view). */ onVisible?: (items:MediaItem[])=>void; /** Host buttons for the picked files in the selection bar. */ selectionActions?: (items:MediaItem[])=>MediaAction[] }
/** Media browser with explicit native-authorized physical starring. */
export function MediaLibrary({selected,onSelect,roots={},outputRevision=0,filter='',sort='date',view='tiles',type='all',marks,actions,indexed,onFolder,onVisible,selectionActions,ratings}:MediaLibraryProps){
 const {t}=useI18n();
 const blur=usePrivacyBlur();
 const startTileDrag=useContext(MediaTileDrag);
 const dropBox=useRef<HTMLElement>(null),selectRef=useRef(onSelect);selectRef.current=onSelect;
 const native=isTauri();
 const [listing,setListing]=useState<MediaListing|null>(null);
 const [treeRoot,setTreeRoot]=useState('');
 const [directories,setDirectories]=useState<Record<string,MediaListing>>({});
 const [expanded,setExpanded]=useState<Set<string>>(()=>new Set());
 const [folderErrors,setFolderErrors]=useState<Record<string,string>>({});
 const pendingFolders=useRef(new Set<string>());
 const mounted=useRef(false);
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false;};},[]);
 const [dropped,setDropped]=useState<MediaItem[]>([]);
 const [error,setError]=useState('');
 const [selectMode,setSelectMode]=useState(false),[picked,setPicked]=useState<Set<string>>(()=>new Set());
 const lastPicked=useRef('');
 // Delete goes to the OS trash; permanent deletion is an explicit per-confirmation option or the fallback for drives without a trash.
 const [permanent,setPermanent]=useState(false),[confirmPermanent,setConfirmPermanent]=useState<MediaItem[]|null>(null);
 const [confirmDelete,setConfirmDeleteRaw]=useState<MediaItem[]|null>(null),[deleting,setDeleting]=useState(false),[deleteStatus,setDeleteStatus]=useState('');
 // Bulk star/unstar/export: one listing refresh after the whole batch instead of one per moved file.
 const [bulkBusy,setBulkBusy]=useState(false),bulkMoving=useRef(false);const busy=deleting||bulkBusy;
 const selectionScope=useRef('');selectionScope.current=JSON.stringify([listing?.path,filter,type]);
 const canDelete=(item:MediaItem)=>native&&!!item.path&&(underRoot(item.path,roots.output)||underRoot(item.path,roots.input));
 const togglePicked=(path:string)=>setPicked(old=>{const next=new Set(old);if(next.has(path))next.delete(path);else if(next.size<500)next.add(path);return next;});
 const setConfirmDelete=(items:MediaItem[]|null)=>{setPermanent(false);setConfirmDeleteRaw(items);};
 const performTrash=async(items:MediaItem[])=>{
  const scope=selectionScope.current;
  setConfirmDelete(null);setDeleting(true);setError('');setDeleteStatus('');
  try{const report=await trashMedia(items.map(item=>item.path!));
   if(!mounted.current)return;
   setPicked(new Set(scope===selectionScope.current?[...report.failed,...report.unavailable]:[]));
   setDeleteStatus(t('media.trash.done',{count:report.trashed.length}));
   if(report.failed.length)setError([t('media.delete.failed',{count:report.failed.length}),...report.errors].join('\n'));
   const left=items.filter(item=>report.unavailable.includes(item.path!));
   if(left.length)setConfirmPermanent(left);
  }
  catch(e){if(mounted.current)setError(String(e));}
  finally{if(mounted.current)setDeleting(false);}
 };
 const performDelete=async(items:MediaItem[])=>{
  const scope=selectionScope.current;
  setConfirmDelete(null);setConfirmPermanent(null);setDeleting(true);setError('');setDeleteStatus('');
  try{const report=await deleteMedia(items.map(item=>item.path!));if(mounted.current){setPicked(new Set(scope===selectionScope.current?report.failed:[]));setDeleteStatus(t('media.delete.done',{count:report.deleted.length}));if(report.failed.length)setError([t('media.delete.failed',{count:report.failed.length}),...(report.errors??[])].join('\n'));}}
  catch(e){if(mounted.current)setError(String(e));}
  finally{if(mounted.current)setDeleting(false);}
 };
 const [dragging,setDragging]=useState(false);
 // The folder under the pointer during a tile drag gets an explicit highlight; the section tint stays for foreign OS-file drags only.
 const [dropHover,setDropHover]=useState('');
 const dragGhost=useRef<HTMLDivElement|null>(null);
 // Explicit copy-in field: a pasted picture or a dropped picture/video becomes a new file in Input.
 const intake=useRef<HTMLInputElement>(null);const [intakeStatus,setIntakeStatus]=useState('');
 // Right-click menu on a file tile: open its folder in the system file manager (native only) plus the host's feature entries.
 const [menu,setMenu]=useState<{x:number;y:number;item:MediaItem;actions:MediaAction[]}|null>(null);
 useEffect(()=>{if(!menu)return;const close=()=>setMenu(null);const key=(e:KeyboardEvent)=>{if(e.key==='Escape')close();};
  // Wheel, not scroll: right-clicking a partly hidden tile focuses it and its box scrolls it into view, which must not close the menu just opened.
  window.addEventListener('click',close);window.addEventListener('keydown',key);window.addEventListener('resize',close);window.addEventListener('wheel',close,true);
  return()=>{window.removeEventListener('click',close);window.removeEventListener('keydown',key);window.removeEventListener('resize',close);window.removeEventListener('wheel',close,true);};},[menu]);
 const onMenu=(item:MediaItem|null)=>(e:React.MouseEvent)=>{const extra=item?actions?.(item)??[]:[];if(!item||(!(native&&item.path)&&!extra.length))return;e.preventDefault();setMenu({x:e.clientX,y:e.clientY,item,actions:extra});};
 const reveal=(path:string)=>{setMenu(null);invoke('native_media_reveal',{path}).catch(e=>setError(String(e)));};
 const version=useRef(0);
 const pendingOpen=useRef<{path:string;levels:number;picked:boolean}|null>(null);
 const lastOutputRevision=useRef(outputRevision);
 const [depth,setDepth]=usePref('media.depth',3,isDepth);
 const rawRoot=roots.output?roots.output.replace(/[\\/]+$/,'')+'/raw':undefined;
 const starredRoot=roots.output?roots.output.replace(/[\\/]+$/,'')+'/starred':undefined;
 const open=async(path:string,levels=depth,picked=false)=>{
  const v=++version.current;
  pendingOpen.current={path,levels,picked};
  // Cached refreshes may paint immediately, but navigation commits only after a successful listing.
  const key=`${path}\0${levels}`;const cached=listing?.path===path?listings.get(key):undefined;if(cached){setListing(cached);setError('');}
  try{const next=await listMedia(path,levels);if(v===version.current){listings.set(key,next);setListing(next);setError('');setDirectories(d=>({...d,[next.path]:next}));setFolderErrors(errors=>({...errors,[next.path]:''}));setTreeRoot(root=>underRoot(next.path,roots.output)?treeAnchor(roots.output!):underRoot(next.path,roots.input)?treeAnchor(roots.input!):!picked&&underRoot(next.path,root)?root:next.path);setExpanded(paths=>new Set([...paths,next.path]));}}
  catch(e){if(v===version.current){listings.delete(key);setError(String(e));if(cached)setListing(l=>l===cached?null:l);}} // a stale cached view must not outlive a folder that failed to list
  finally{if(v===version.current)pendingOpen.current=null;}
 };
 // The output folder is the natural start once an environment is known; before that, home.
 useEffect(()=>{if(native)void open(rawRoot??roots.input??'');return()=>{version.current++;};},[native,roots.output,roots.input]);
 const inOutput=!!listing&&underRoot(listing.path,roots.output);
 const inStarred=!!listing&&underRoot(listing.path,starredRoot);
 const canStar=(item:MediaItem)=>native&&!!item.path&&underRoot(item.path,roots.output)&&!underRoot(item.path,roots.input);
 useEffect(()=>{
  if(lastOutputRevision.current===outputRevision)return;
  lastOutputRevision.current=outputRevision;
  const target=pendingOpen.current??(listing?{path:listing.path,levels:depth,picked:false}:null);
  if(target&&underRoot(target.path,roots.output))void open(target.path,target.levels,target.picked);
 },[outputRevision]); // eslint-disable-line react-hooks/exhaustive-deps
 useEffect(()=>{
  // A batch move fires one event per file; every mounted browser re-lists once per batch, not per file.
  let queued=false;
  const moved=(event:Event)=>{const move=(event as CustomEvent<MediaRelocation>).detail;setDropped(items=>items.map(item=>relocatedMediaItem(item,move)));if(bulkMoving.current||queued)return;queued=true;
   queueMicrotask(()=>{queued=false;if(bulkMoving.current)return;listings.clear();thumbs.clear();setPicked(new Set());setDirectories({});if(listing)void open(listing.path);});};
  window.addEventListener('deas-media-relocated',moved);return()=>window.removeEventListener('deas-media-relocated',moved);
 },[listing]);
 useEffect(()=>{
  const removed=(event:Event)=>{const {deleted}=(event as CustomEvent<MediaDeletion>).detail;
   listings.clear();thumbs.clear();version.current++;setMenu(null);
   setListing(old=>old?{...old,entries:old.entries.filter(entry=>!deleted.includes(entry.path))}:old);
   setDirectories(old=>Object.fromEntries(Object.entries(old).map(([path,data])=>[path,{...data,entries:data.entries.filter(entry=>!deleted.includes(entry.path))}])));
   setDropped(old=>old.filter(item=>!item.path||!deleted.includes(item.path)));setPicked(old=>new Set([...old].filter(path=>!deleted.includes(path))));
  };
  window.addEventListener('deas-media-deleted',removed);return()=>window.removeEventListener('deas-media-deleted',removed);
 },[]);
 useEffect(()=>{
  const restored=()=>{listings.clear();setDirectories({});if(listing)void open(listing.path);};
  window.addEventListener('deas-media-restored',restored);return()=>window.removeEventListener('deas-media-restored',restored);
 },[listing]);
 useEffect(()=>{setPicked(new Set());lastPicked.current='';setDeleteStatus('');},[listing?.path,filter,type,depth]);
 // New search results keep only the picks still shown, so the count never includes hidden files.
 useEffect(()=>{if(!indexed)return;const shown=new Set(indexed.map(e=>e.path));setPicked(old=>{const next=new Set([...old].filter(p=>shown.has(p)));return next.size===old.size?old:next;});},[indexed]);
 const changeDepth=(levels:number)=>{setDepth(levels);if(listing)void open(listing.path,levels);};
 const rootName=underRoot(treeRoot,roots.output)?'root':underRoot(treeRoot,roots.input)?t('media.root.input'):treeRoot.split(/[\\/]+/).filter(Boolean).at(-1)??treeRoot;
 const parent=listing?.parent&&underRoot(listing.parent,treeRoot)&&normalizedPath(listing.path)!==normalizedPath(treeRoot)?listing.parent:null;
 const addDropped=(items:(MediaItem|null)[])=>{const valid=items.filter((i):i is MediaItem=>!!i);if(valid.length){setDropped(d=>[...valid,...d]);selectRef.current(valid[0]);}};
 const dropPaths=async(paths:string[])=>{
  try{const entries=await describeMedia(paths);if(!mounted.current)return;const folder=entries.find(e=>e.kind==='directory');if(folder)void open(folder.path,depth,true);addDropped(entries.map(itemFromEntry));}
  catch(e){setError(String(e));}
 };
 const currentDrop=useRef(dropPaths);currentDrop.current=dropPaths;
 const ingested=async(paths:string[])=>{
  if(!mounted.current||!paths.length)return;
  if(roots.input)await open(roots.input,depth,true);
  const item=itemFromEntry((await describeMedia(paths.slice(-1)))[0]);
  if(item&&mounted.current){selectRef.current(item);setIntakeStatus(t('media.intake.done',{name:item.name}));}
 };
 const pasteFiles=async(files:Blob[])=>{
  try{await ingested(await pasteToInput(files));}
  catch(e){if(mounted.current)setIntakeStatus(String(e));}
 };
 const copyIn=async(paths:string[])=>{
  try{const copied:string[]=[];for(const path of paths)copied.push(await invoke<string>('native_media_copy_in',{path}));await ingested(copied);}
  catch(e){if(mounted.current)setIntakeStatus(String(e));}
 };
 const intakeActions=useRef({pasteFiles,copyIn});intakeActions.current={pasteFiles,copyIn};
 // Ctrl+V while the panel (or nothing) has focus; text fields keep their own paste and a modal owns its pastes.
 useEffect(()=>{
  if(!native||!roots.input)return;
  const paste=(event:ClipboardEvent)=>{
   const el=dropBox.current,target=event.target;
   if(event.defaultPrevented||!el||el.closest('[hidden]')||!(target instanceof Element))return;
   const modal=document.querySelector('dialog[open], [aria-modal="true"]');
   if((modal&&!modal.contains(el))||!(el.contains(target)||target===document.body)||(target!==intake.current&&target.closest('input, textarea, [contenteditable="true"]')))return;
   const media=target===intake.current?[...(event.clipboardData?.files??[])].filter(f=>f.type.startsWith('image/')):pastedPictures(event);
   if(!media.length){if(event.clipboardData?.files.length||target===intake.current)setIntakeStatus(t('media.intake.ignored'));return;}
   event.preventDefault();void intakeActions.current.pasteFiles(media);
  };
  document.addEventListener('paste',paste);return()=>document.removeEventListener('paste',paste);
 },[native,roots.input]);
 // Native webviews deliver OS drops as paths; the HTML5 handlers below serve the browser preview.
 useEffect(()=>{
  if(!native)return;
  let alive=true,unlisten:(()=>void)|undefined;
  void (async()=>{
   try{const stop=await getCurrentWebview().onDragDropEvent(e=>{
    // A modal owns its drops; retained background browsers must not consume them too.
    const modal=document.querySelector('dialog[open], [aria-modal="true"]'),el=dropBox.current;
    if(!el||el.closest('[hidden]')||(modal&&!modal.contains(el))){setDragging(false);return;}
    if(e.payload.type!=='leave'){
     const r=el.getBoundingClientRect(),{x,y}=dropCssPoint(e.payload.position);
     if(r.width<=0||r.height<=0||x<r.left||x>r.right||y<r.top||y>r.bottom){setDragging(false);return;}
     const field=intake.current?.getBoundingClientRect();
     if(e.payload.type==='drop'&&field&&field.width>0&&x>=field.left&&x<=field.right&&y>=field.top&&y<=field.bottom){setDragging(false);void intakeActions.current.copyIn(e.payload.paths);return;}
    }
    if(e.payload.type==='enter'||e.payload.type==='over')setDragging(true);
    else{setDragging(false);if(e.payload.type==='drop')void currentDrop.current(e.payload.paths);}
   });if(alive)unlisten=stop;else stop();}
   catch(e){if(alive)setError(String(e));} // drag & drop unavailable must not take the library down
  })();
  return()=>{alive=false;unlisten?.();};
 },[native]);
 // One HTML5 drag ends with dragend on the source or a drop anywhere: both remove the ghost card and the folder highlight.
 useEffect(()=>{
  const end=()=>{setDragging(false);setDropHover('');dragGhost.current?.remove();dragGhost.current=null;};
  window.addEventListener('dragend',end);window.addEventListener('drop',end);
  return()=>{window.removeEventListener('dragend',end);window.removeEventListener('drop',end);dragGhost.current?.remove();dragGhost.current=null;};
 },[]);
 const pick=async()=>{
  try{const folder=await invoke<string|null>('native_pick_directory',{title:t('media.pickTitle')});if(folder)void open(folder,depth,true);}
  catch(e){setError(String(e));}
 };
 const choose=(entry:MediaEntry)=>{const item=itemFromEntry(entry);if(item)onSelect(item);};
 const folderRef=useRef(onFolder);folderRef.current=onFolder;
 useEffect(()=>{if(listing)folderRef.current?.(listing.path);},[listing?.path]);
 const visible=useMemo(()=>{const q=filter.trim().toLowerCase();return (indexed??listing?.entries)?.filter(e=>e.kind==='file'&&e.media&&(type==='all'||e.media===type)&&(!q||e.name.toLowerCase().includes(q)))
  .sort((a,b)=>sort==='rating'?((ratings?.get(b.path)??0)-(ratings?.get(a.path)??0))||(b.modified-a.modified):sort==='date'?b.modified-a.modified:sort==='size'?b.size-a.size:a.name.localeCompare(b.name))??[];},[listing,indexed,filter,sort,type,ratings]);
 const visibleRef=useRef(onVisible);visibleRef.current=onVisible;
 useEffect(()=>{visibleRef.current?.(visible.map(itemFromEntry).filter((i):i is MediaItem=>!!i));},[visible]);
 const selectable=visible.filter(entry=>!entry.symlink&&canDelete(itemFromEntry(entry)!));
 const pickedItems=selectable.filter(entry=>picked.has(entry.path)).map(entry=>itemFromEntry(entry)!);
 const starable=pickedItems.filter(item=>canStar(item)&&!underRoot(item.path!,starredRoot));
 const unstarable=pickedItems.filter(item=>canStar(item)&&underRoot(item.path!,starredRoot));
 const exportable=pickedItems.filter(item=>underRoot(item.path!,roots.output)&&!underRoot(item.path!,roots.input));
 const bulkStar=async(items:MediaItem[],unstar:boolean)=>{
  if(!items.length||busy)return;
  const scope=selectionScope.current,folder=listing?.path;
  setBulkBusy(true);setError('');setDeleteStatus('');bulkMoving.current=true;
  const failed:string[]=[],errors:string[]=[];let moved=0;
  // starMedia only rejects per file; every outcome is collected before the single refresh.
  for(const item of items){try{await starMedia(item.path!,unstar);moved++;}catch(e){failed.push(item.path!);errors.push(`${item.name}: ${String(e)}`);}}
  bulkMoving.current=false;listings.clear();thumbs.clear();
  if(!mounted.current)return;
  setDirectories({});
  // A successful re-list clears errors, so the batch report is set after it.
  if(folder)await open(folder);
  if(!mounted.current)return;
  setPicked(new Set(scope===selectionScope.current?failed:[]));setBulkBusy(false);
  setDeleteStatus(t(unstar?'media.bulk.unstarred':'media.bulk.starred',{count:moved}));
  if(failed.length)setError([t('media.bulk.failed',{count:failed.length}),...errors].join('\n'));
 };
 const bulkExport=async(items:MediaItem[])=>{
  if(!items.length||busy)return;
  setBulkBusy(true);setError('');setDeleteStatus('');
  try{const batch=await exportManyWithoutMetadata(items.map(item=>item.path!),t('media.bulk.exportTitle'));
   if(mounted.current&&batch){setDeleteStatus(t('media.bulk.exported',{count:batch.exported.length,folder:batch.folder}));if(batch.failed.length)setError([t('media.bulk.failed',{count:batch.failed.length}),...batch.failed.map(f=>`${f.source.split(/[\\/]/).at(-1)}: ${f.error}`)].join('\n'));}}
  catch(e){if(mounted.current)setError(String(e));}
  finally{if(mounted.current)setBulkBusy(false);}
 };
 // Folders: user folders live below Output → raw / starred; only owned Output files move (Input/external stay put).
 const isDestination=(path:string)=>native&&(underRoot(path,rawRoot)||underRoot(path,starredRoot));
 const isRenamable=(path:string)=>isDestination(path)&&normalizedPath(path)!==normalizedPath(rawRoot!)&&normalizedPath(path)!==normalizedPath(starredRoot!);
 const movable=pickedItems.filter(canStar);
 const [moveAsk,setMoveAsk]=useState<MediaItem[]|null>(null);
 const [folderAsk,setFolderAsk]=useState<{kind:'new'|'rename';path:string;name:string}|null>(null);
 const [folderMenu,setFolderMenu]=useState<{x:number;y:number;path:string;name:string}|null>(null);
 useEffect(()=>{if(!folderMenu)return;const close=()=>setFolderMenu(null);const key=(e:KeyboardEvent)=>{if(e.key==='Escape')close();};window.addEventListener('click',close);window.addEventListener('keydown',key);window.addEventListener('wheel',close,true);return()=>{window.removeEventListener('click',close);window.removeEventListener('keydown',key);window.removeEventListener('wheel',close,true);};},[folderMenu]);
 const choices=():FolderChoice[]=>{
  const out=new Map<string,string>();
  const add=(path:string)=>{if(!isDestination(path))return;const base=underRoot(path,starredRoot)?starredRoot!:rawRoot!;const rest=normalizedPath(path).slice(normalizedPath(base).length).replace(/^\//,'');out.set(path,`${t(base===starredRoot?'media.root.starred':'media.root.output')}${rest?' / '+rest:''}`);};
  [rawRoot,starredRoot,listing?.path].forEach(p=>p&&add(p));
  Object.values(directories).forEach(d=>{add(d.path);d.entries.forEach(e=>{if(e.kind==='directory'&&!e.symlink)add(e.path);});});
  return [...out].map(([path,label])=>({path,label})).sort((a,b)=>a.label.localeCompare(b.label));
 };
 const afterOrganize=async(folder?:string)=>{
  listings.clear();thumbs.clear();
  if(!mounted.current)return;
  setDirectories({});
  const here=folder??listing?.path;
  if(here)await open(here);
 };
 const moveItems=async(items:MediaItem[],folder:string,create='')=>{
  const eligible=items.filter(canStar);
  if(!eligible.length||busy)return;
  const scope=selectionScope.current;
  setBulkBusy(true);setError('');setDeleteStatus('');bulkMoving.current=true;
  try{
   const target=create?await createMediaFolder(folder,create):folder;
   const report=await moveMedia(eligible.map(item=>item.path!),target);
   bulkMoving.current=false;await afterOrganize();
   if(!mounted.current)return;
   setPicked(new Set(scope===selectionScope.current?report.failed.map(f=>f.path):[]));
   setDeleteStatus(t('media.move.done',{count:report.moved.length}));
   if(report.failed.length)setError([t('media.bulk.failed',{count:report.failed.length}),...report.failed.map(f=>`${f.path.split(/[\\/]/).at(-1)}: ${f.error}`)].join('\n'));
  }catch(e){bulkMoving.current=false;if(mounted.current){await afterOrganize();setError(String(e));}}
  finally{bulkMoving.current=false;if(mounted.current)setBulkBusy(false);}
 };
 const dropOnFolder=(folder:string,item:MediaItem|null)=>{
  if(!item?.path||!isDestination(folder))return;
  // Dragging one of the picked tiles moves the whole selection.
  const many=selectMode&&picked.has(item.path)?pickedItems:[item];
  void moveItems(many,folder);
 };
 const finishFolder=async(ask:{kind:'new'|'rename';path:string;name:string},name:string)=>{
  setFolderAsk(null);setBulkBusy(true);setError('');setDeleteStatus('');
  try{
   if(ask.kind==='new'){await createMediaFolder(ask.path,name);await afterOrganize();if(mounted.current)setDeleteStatus(t('media.folder.created',{name}));return;}
   bulkMoving.current=true;
   const report=await renameMediaFolder(ask.path,name);
   bulkMoving.current=false;
   const inside=listing&&underRoot(listing.path,ask.path);
   await afterOrganize(inside?report.path:undefined);
   if(!mounted.current)return;
   setDeleteStatus(t('media.folder.renamed',{name,count:report.moved.length}));
   const problems=[...(report.left?[t('media.folder.left')]:[]),...report.failed.map(f=>`${f.path.split(/[\\/]/).at(-1)}: ${f.error}`)];
   if(problems.length)setError(problems.join('\n'));
  }catch(e){if(mounted.current)setError(String(e));}
  finally{bulkMoving.current=false;if(mounted.current)setBulkBusy(false);}
 };
 const loadFolder=async(path:string)=>{
  if(pendingFolders.current.has(path))return;
  pendingFolders.current.add(path);
  setFolderErrors(errors=>({...errors,[path]:''}));
  try{const next=await listMedia(path,1);if(mounted.current)setDirectories(d=>({...d,[path]:next}));}
  catch(e){if(mounted.current)setFolderErrors(errors=>({...errors,[path]:String(e)}));}
  finally{pendingFolders.current.delete(path);}
 };
 const toggleFolder=(path:string)=>{
  if(expanded.has(path)){setExpanded(paths=>{const next=new Set(paths);next.delete(path);return next;});return;}
  setExpanded(paths=>new Set([...paths,path]));
  if(!directories[path])void loadFolder(path);
 };
 useEffect(()=>{
  if(!listing||!treeRoot)return;
  const relative=normalizedPath(listing.path).slice(normalizedPath(treeRoot).length).split('/').filter(Boolean);
  const separator=listing.path.includes('\\')?'\\':'/';
  const parents=[treeRoot,...relative.slice(0,-1).map((_,i)=>normalizedPath(treeRoot).replace(/\//g,separator)+separator+relative.slice(0,i+1).join(separator))];
  setExpanded(paths=>new Set([...paths,...parents]));
  parents.forEach((path,i)=>{
   const child=i<relative.length?relative[i]:undefined;
   if(!directories[path]||(child&&!directories[path].entries.some(e=>e.kind==='directory'&&e.name===child)))void loadFolder(path);
  });
 },[treeRoot,listing]); // Reuse expansion loading, including fixed children just created by native listing.
 const folderBranch=(path:string,name:string,symlink=false,ancestors:string[]=[]):React.ReactNode=>{
  const data=directories[path],isOpen=expanded.has(path);
  const children=data?.entries.filter(e=>e.kind==='directory'&&e.path!==path&&!ancestors.includes(e.path)).sort((a,b)=>a.name.localeCompare(b.name));
  const target=isDestination(path);
  return <li key={path}><div className="media-folder-row" data-media-folder-drop={target?path:undefined} data-drop-hover={dropHover===path?path:undefined} title={target?t('media.move.dropHint',{name}):undefined}
   onDragOver={target?e=>{if(e.dataTransfer.types.includes(MEDIA_DRAG)){e.preventDefault();e.stopPropagation();e.dataTransfer.dropEffect='move';setDropHover(path);}}:undefined}
   onDragLeave={target?()=>setDropHover(old=>old===path?'':old):undefined}
   onDrop={target?e=>{const item=draggedItem(e.dataTransfer);if(!item)return;e.preventDefault();e.stopPropagation();setDragging(false);setDropHover('');dropOnFolder(path,item);}:undefined}
   onContextMenu={target?e=>{e.preventDefault();setMenu(null);setFolderMenu({x:e.clientX,y:e.clientY,path,name});}:undefined}><button type="button" className="media-folder-toggle" aria-expanded={isOpen} aria-label={t(isOpen?'media.collapseFolder':'media.expandFolder',{name})} onClick={()=>void toggleFolder(path)}>{isOpen?'▾':'▸'}</button><button type="button" className="media-folder-name" aria-label={name} title={path} aria-current={listing?.path===path?'location':undefined} onClick={()=>void open(path)}>{name}{symlink&&<span className="media-symlink" aria-label={t('media.symlink')}> ⤳</span>}</button></div>
   {isOpen&&(folderErrors[path]?<p className="media-error" role="alert">{folderErrors[path]}</p>:data?<><ul>{children?.map(e=>folderBranch(e.path,e.name,e.symlink,[...ancestors,path]))}</ul>{data.truncated&&listing?.path!==path&&<p className="media-help">{t('media.truncated')}</p>}</>:<p className="media-help" role="status">{t('media.loadingFolders')}</p>)}
  </li>;
 };
 // Videos get FFmpeg stills, never <video> tiles: each would open one GStreamer pipeline in WebKitGTK.
 const pathMarks=useMemo(()=>new Map([...(marks??[])].map(([path,label])=>[normalizedPath(path),label])),[marks]);
 const mark=(path?:string)=>path?pathMarks.get(normalizedPath(path)):undefined;
 // Beside the button, so the tile's accessible name stays the file name.
 const badge=(path?:string)=>mark(path)&&<span className="media-mark">{mark(path)}</span>;
 const tileDragProps=(item:MediaItem|null)=>{
  if(startTileDrag&&item?.path&&!selectMode)return {
   draggable:false,'data-reference-tile-drag':true,
   onPointerDown:(e:React.PointerEvent<HTMLButtonElement>)=>startTileDrag(item,e,target=>{
    if(target&&target===intake.current&&item.path)void copyIn([item.path]);
    const folder=target?.closest('[data-media-folder-drop]')?.getAttribute('data-media-folder-drop');
    if(folder&&dropBox.current?.contains(target!))dropOnFolder(folder,item);
   }),
  };
  return {draggable:!!item,onDragStart:(e:React.DragEvent<HTMLButtonElement>)=>{if(item){dragItem(e.dataTransfer,item);if(canStar(item))e.dataTransfer.effectAllowed='copyMove';
   dragGhost.current?.remove();const ghost=startDragGhost(item);dragGhost.current=ghost;
   if(typeof e.dataTransfer.setDragImage==='function')e.dataTransfer.setDragImage(ghost,28,20);
  }}};
 };
 const thumb=(media:string|null,src:string|null)=>media==='image'&&src?<img src={src} alt="" draggable={false} loading="lazy"/>:<span className="media-glyph" aria-hidden="true">{media==='video'?'▶':media==='audio'?'♪':'▸'}</span>;
 return <aside ref={dropBox} className={`media-library${dragging?' is-dragging':''}${blur?' is-blurred':''}`} data-view={view} aria-label={t('media.title')}
  onDragOver={e=>{if(e.dataTransfer.types.includes(MEDIA_DRAG))return;e.preventDefault();setDragging(true);}} onDragLeave={()=>setDragging(false)}
  onDrop={e=>{e.preventDefault();setDragging(false);addDropped([...e.dataTransfer.files].map(itemFromFile));}}>
  <header className="media-header"><h2>{t('media.title')}</h2>
   {(roots.input||roots.output)&&<div className="media-roots" role="group" aria-label={t('media.roots')}>{(['output','starred','input'] as const).map(key=>{const path=key==='output'?rawRoot:key==='starred'?starredRoot:roots.input;return path&&<button key={key} type="button" data-media-root={key} aria-pressed={!!listing&&(key==='output'?inOutput&&!inStarred&&!underRoot(listing.path,roots.input):key==='starred'?inStarred:underRoot(listing.path,roots.input))} onClick={()=>void open(path)}>{t(`media.root.${key}`)}</button>;})}</div>}

   <label className="media-depth"><span>{t('media.depth')}</span><select value={depth} onChange={e=>changeDepth(Number(e.target.value))}>{depths.map(d=><option key={d} value={d}>{d}</option>)}</select></label>
   {native&&roots.input&&<input ref={intake} type="text" readOnly className="media-intake" data-media-intake aria-label={t('media.intake.label')} placeholder={t('media.intake.label')} title={t('media.intake.hint')} value=""
    onDragOver={e=>{if(e.dataTransfer.types.includes(MEDIA_DRAG)){e.preventDefault();e.stopPropagation();}}}
    onDrop={e=>{const item=draggedItem(e.dataTransfer);if(!item)return;e.preventDefault();e.stopPropagation();setDragging(false);if(item.path)void copyIn([item.path]);else setIntakeStatus(t('media.intake.ignored'));}}/>}
   {intakeStatus&&<span className="media-intake-status" role="status">{intakeStatus}</span>}
   <span className="media-drop-hint">{t(native?'media.dropHelp':'media.browserHelp')}</span>
   {native&&<button type="button" data-media-select aria-pressed={selectMode} disabled={busy} onClick={()=>{setSelectMode(value=>!value);setPicked(new Set());}}>{t(selectMode?'media.select.cancel':'media.select.start')}</button>}
   {listing&&isDestination(listing.path)&&<button type="button" data-media-folder-new disabled={busy} onClick={()=>setFolderAsk({kind:'new',path:listing.path,name:listing.path.split(/[\\/]/).filter(Boolean).at(-1)??''})}>{t('media.folder.new')}</button>}
   <button type="button" disabled={!native||deleting} onClick={()=>void pick()}>{t('media.openFolder')}</button></header>
  <div className="media-browser">
   {listing&&<nav className="media-folders" aria-label={t('media.folders')}>
    <div className="media-path" aria-label={t('media.currentFolder')}><button type="button" disabled={!parent} aria-label={t('media.up')} onClick={()=>parent&&void open(parent)}>↑</button></div>
    <ul>{treeRoot&&folderBranch(treeRoot,rootName)}</ul>
   </nav>}
   <div className="media-files">
  {(selectMode||picked.size>0)&&<div className="media-selection" role="group" aria-label={t('media.select.title')}><span>{t('media.select.count',{count:picked.size})}</span><button type="button" disabled={busy||!selectable.length||selectable.length>500} title={selectable.length>500?t('media.select.limit'):undefined} onClick={()=>setPicked(new Set(selectable.map(entry=>entry.path)))}>{t('media.select.all')}</button><button type="button" disabled={busy||!picked.size} onClick={()=>setPicked(new Set())}>{t('media.select.clear')}</button>{roots.output&&<><button type="button" data-media-bulk="star" disabled={busy||!starable.length} title={t('media.bulk.starHint')} onClick={()=>void bulkStar(starable,false)}>{t('media.bulk.star',{count:starable.length})}</button><button type="button" data-media-bulk="unstar" disabled={busy||!unstarable.length} title={t('media.bulk.unstarHint')} onClick={()=>void bulkStar(unstarable,true)}>{t('media.bulk.unstar',{count:unstarable.length})}</button><button type="button" data-media-bulk="move" disabled={busy||!movable.length} title={t('media.move.hint')} onClick={()=>setMoveAsk(movable)}>{t('media.move.to',{count:movable.length})}</button><button type="button" data-media-bulk="export" disabled={busy||!exportable.length} title={t('media.bulk.exportHint')} onClick={()=>void bulkExport(exportable)}>{t('media.bulk.export',{count:exportable.length})}</button></>}{selectionActions?.(pickedItems).map(a=><button key={a.label} type="button" data-media-bulk-action disabled={busy||!!a.blocked} title={a.blocked||a.hint} onClick={a.onClick}>{a.label}</button>)}<button type="button" disabled={busy||!picked.size} onClick={()=>setConfirmDelete(selectable.filter(entry=>picked.has(entry.path)).map(entry=>itemFromEntry(entry)!))}>{t('media.delete.selected')}</button></div>}
  {deleteStatus&&<p className="media-help" role="status">{deleteStatus}</p>}
  {deleting&&<p className="media-help" role="status">{t('media.delete.busy')}</p>}{bulkBusy&&<p className="media-help" role="status">{t('media.bulk.busy')}</p>}
  {dropped.length>0&&<ul className="media-list" aria-label={t('media.dropped')}>{dropped.filter(i=>type==='all'||i.media===type).map((item,i)=><li key={`${item.src}-${i}`} data-mark={mark(item.path)}><button type="button" data-media={item.media} aria-current={selected?.src===item.src} {...tileDragProps(item)} onContextMenu={onMenu(item)} onClick={()=>onSelect(item)}>{thumb(item.media,item.src)}<span className="media-name">{item.name}</span></button>{badge(item.path)}{canStar(item)&&<StarMediaButton item={item}/>}</li>)}</ul>}
  {error&&<p className="media-error" role="alert">{error}</p>}
  {listing&&<Tiles folder={indexed?`index\0${listing.path}`:listing.path} layout={view} className="media-list" aria-label={t('media.entries')} items={visible} render={entry=><li key={entry.path} data-mark={mark(entry.path)} data-picked={picked.has(entry.path)||undefined}><button type="button" data-kind={entry.kind} data-media={entry.media??undefined} aria-current={selected?.path===entry.path} title={entry.name} {...tileDragProps(itemFromEntry(entry))} onContextMenu={onMenu(itemFromEntry(entry))} disabled={busy} onClick={e=>{
   // Select mode: plain/Ctrl click toggles, Shift click takes the whole range. Outside it, Ctrl/Alt click starts selecting here.
   if(!selectMode){if((e.ctrlKey||e.metaKey||e.altKey)&&!entry.symlink&&canDelete(itemFromEntry(entry)!)){setSelectMode(true);setPicked(new Set([entry.path]));lastPicked.current=entry.path;}else choose(entry);return;}
   if(!entry.symlink&&canDelete(itemFromEntry(entry)!)){if(e.shiftKey&&lastPicked.current){const from=visible.findIndex(x=>x.path===lastPicked.current),to=visible.findIndex(x=>x.path===entry.path);if(from>=0&&to>=0){const [a,b]=from<to?[from,to]:[to,from];setPicked(old=>{const next=new Set(old);visible.slice(a,b+1).forEach(x=>next.add(x.path));return next;});lastPicked.current=entry.path;return;}}togglePicked(entry.path);lastPicked.current=entry.path;}
  }}>{native&&(entry.media==='image'||entry.media==='video')?<Thumb key={thumbKey(entry)} entry={entry}/>:native&&entry.media==='audio'?<AudioWave key={thumbKey(entry)} entry={entry}/>:thumb(entry.media,null)}<span className="media-name">{entry.name}{entry.symlink&&<span className="media-symlink" aria-label={t('media.symlink')}> ⤳</span>}</span></button>{native&&canDelete(itemFromEntry(entry)!)&&<input className="media-pick" type="checkbox" aria-label={t('media.select.file',{name:entry.name})} checked={picked.has(entry.path)} disabled={busy} onChange={()=>togglePicked(entry.path)} onClick={e=>e.stopPropagation()}/>}{badge(entry.path)}{!selectMode&&canStar(itemFromEntry(entry)!)&&<StarMediaButton key={`${entry.path}:${outputRevision}`} item={itemFromEntry(entry)!}/>}</li>}/>}
  {menu&&<div className="media-menu" role="menu" aria-label={menu.item.name} style={{left:Math.min(menu.x,window.innerWidth-200),top:Math.min(menu.y,window.innerHeight-48*(2+menu.actions.length))}}>
   {menu.actions.map((a,i)=><button key={a.label} type="button" role="menuitem" autoFocus={i===0} disabled={!!a.blocked} title={a.blocked?undefined:a.hint} onClick={()=>{setMenu(null);a.onClick();}}>{a.label}{a.blocked&&<small>{a.blocked}</small>}</button>)}
   {native&&menu.item.path&&<button type="button" role="menuitem" autoFocus={!menu.actions.length} onClick={()=>reveal(menu.item.path!)}>{revealLabel(t('media.reveal'))}</button>}
   {native&&menu.item.path&&<button type="button" role="menuitem" disabled={deleting||!canDelete(menu.item)} title={!canDelete(menu.item)?t('media.delete.owned'):undefined} onClick={()=>{setConfirmDelete([menu.item]);setMenu(null);}}>{t('media.delete.one')}</button>}</div>}
  {folderMenu&&<div className="media-menu" role="menu" aria-label={t('media.folder.menu',{name:folderMenu.name})} style={{left:Math.min(folderMenu.x,window.innerWidth-200),top:Math.min(folderMenu.y,window.innerHeight-120)}}>
   <button type="button" role="menuitem" autoFocus disabled={busy} onClick={()=>{setFolderAsk({kind:'new',path:folderMenu.path,name:folderMenu.name});setFolderMenu(null);}}>{t('media.folder.new')}</button>
   <button type="button" role="menuitem" disabled={busy||!isRenamable(folderMenu.path)} title={isRenamable(folderMenu.path)?undefined:t('media.folder.fixed')} onClick={()=>{setFolderAsk({kind:'rename',path:folderMenu.path,name:folderMenu.name});setFolderMenu(null);}}>{t('media.folder.rename')}</button></div>}
  {folderAsk&&<FolderNameDialog title={t(folderAsk.kind==='new'?'media.folder.newTitle':'media.folder.renameTitle',{name:folderAsk.name})} initial={folderAsk.kind==='rename'?folderAsk.name:''} onDone={name=>{if(name)void finishFolder(folderAsk,name);else setFolderAsk(null);}}/>}
  {moveAsk&&<MoveDialog count={moveAsk.length} folders={choices()} initial={listing?.path} onDone={choice=>{const items=moveAsk;setMoveAsk(null);if(choice)void moveItems(items,choice.folder,choice.create);}}/>}
  {confirmDelete&&<ConfirmDialog focusCancel={permanent} message={<><strong>{t(permanent?'media.delete.confirm':'media.trash.confirm',{count:confirmDelete.length})}</strong><br/>{t(permanent?'media.delete.warning':'media.trash.warning')}<label className="media-dialog-check"><input type="checkbox" data-media-delete-permanent checked={permanent} onChange={e=>setPermanent(e.target.checked)}/>{t('media.delete.permanentOption')}</label><span className="media-delete-files">{confirmDelete.map(item=>item.name).join('\n')}</span></>} onDone={accepted=>{if(accepted)void (permanent?performDelete:performTrash)(confirmDelete);else setConfirmDelete(null);}}/>}
  {confirmPermanent&&<ConfirmDialog focusCancel message={<><strong>{t('media.trash.unavailable',{count:confirmPermanent.length})}</strong><br/>{t('media.delete.warning')}<span className="media-delete-files">{confirmPermanent.map(item=>item.name).join('\n')}</span></>} onDone={accepted=>{if(accepted)void performDelete(confirmPermanent);else setConfirmPermanent(null);}}/>}
  {listing&&!visible.length&&!error?<p className="media-help">{t('media.empty')}</p>:!indexed&&listing?.truncated?<p className="media-help">{t('media.truncated')}</p>:null}
   </div>
  </div>
 </aside>;
}
