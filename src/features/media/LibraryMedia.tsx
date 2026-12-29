import { revealLabel } from '../../lib/host';
import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { MediaPanel } from './MediaPanel';
import { mediaTypes, mediaViews, type MediaAction, type MediaRoots, type MediaSort, type MediaType, type MediaView } from './MediaLibrary';
import { StarMediaButton } from './StarMediaButton';
import { kindOf, MoviePlayer } from '../wizards/MoviePlayer';
import { RecentlyDeleted } from './RecentlyDeleted';
import { IndexBar, IndexBulkDialog, IndexDetails } from './MediaIndex';
import { MediaReview } from './MediaReview';
import { sendToTveFinish } from '../../lib/tveFinish';
import { ASSEMBLY_MAX, ASSEMBLY_MIN, localVideos, openVideoTool } from '../../lib/videoTools';
import { setPrivacyBlur, usePrivacyBlur } from '../../lib/mediaBlur';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { cancelIndexScan, getIndexItems, INDEX_CHANGED, INDEX_PROGRESS, queryIndex, restoreIndex, scanIndex, type IndexFilters, type IndexResult } from '../../lib/mediaIndex';
import { GenerationMetadata } from '../studio/GenerationMetadata';
import { type MediaEntry, exportWithoutMetadata, normalizedMediaPath, OPEN_RELEASE, sendToTve, takePendingRelease, relocatedMediaItem, type MediaDeletion, type MediaItem, type MediaRelocation } from '../../lib/media';
import { oneOf, usePref } from '../../lib/preferences';
import './libraryMedia.css';

const under=(path:string,root?:string)=>!!root&&(normalizedMediaPath(path)===normalizedMediaPath(root)||normalizedMediaPath(path).startsWith(normalizedMediaPath(root)+'/'));
const toSrc=(path:string)=>isTauri()?convertFileSrc(path):path;
const NONE:MediaEntry[]=[];
const sameItems=(a:MediaItem[],b:MediaItem[])=>a.length===b.length&&a.every((x,i)=>x.path===b[i].path&&x.src===b[i].src);

/** Library → Media: the shared Media browser at full size plus a details pane for the picked file.
 *  Browsing never uploads, moves or runs anything; star, export and delete stay explicit native actions. */
export function LibraryMedia({roots}:{roots:MediaRoots}){
 const {t}=useI18n();
 const [selected,setSelected]=useState<MediaItem|null>(null);
 const [query,setQuery]=useState('');
 const [sort,setSort]=usePref<MediaSort>('library.media.sort','date',oneOf('date','name','size','rating'));
 const [ratings,setRatings]=useState<ReadonlyMap<string,number>>(new Map());
 const [posted,setPosted]=useState<Map<string,string>>(new Map());
 const ratingPathsRef=useRef('');
 const [view,setView]=usePref<MediaView>('library.media.view','thumbs',oneOf(...mediaViews));
 const [type,setType]=usePref<MediaType>('library.media.type','all',oneOf(...mediaTypes));
 const [status,setStatus]=useState<{text:string;error:boolean}|null>(null);
 const [exporting,setExporting]=useState(false);
 const [trashOpen,setTrashOpen]=useState(false);
 // Media index (PLAN L-06 M5): the search field and the facet filters search the current folder and below.
 const native=isTauri();
 const [folder,setFolder]=useState('');
 const [filtersOpen,setFiltersOpen]=usePref<boolean>('library.media.filters',false,(v):v is boolean=>typeof v==='boolean');
 const [filters,setFilters]=useState<IndexFilters>({});
 const [result,setResult]=useState<IndexResult|null>(null);
 const [progress,setProgress]=useState<{done:number;total:number}|null>(null);
 const [indexBusy,setIndexBusy]=useState(false);
 const [indexNote,setIndexNote]=useState<{text:string;error:boolean}|null>(null);
 const [revision,setRevision]=useState(0);
 const [bulk,setBulk]=useState<string[]|null>(null);
 const [askRestore,setAskRestore]=useState(false);
 // Review (L-06 M6): over the files shown now, or over the picked ones.
 const [visibleItems,setVisibleItems]=useState<MediaItem[]>([]);
 useEffect(()=>{
  if(!native){ratingPathsRef.current='';return;}
  let alive=true;
  const load=async(force=false)=>{
   const paths=visibleItems.map(i=>i.path).filter((p):p is string=>!!p);
   const key=[...paths].sort().join('\n');
   if(!force&&ratingPathsRef.current===key)return;
   ratingPathsRef.current=key;
   try{
    const map=new Map<string,number>();const postedMap=new Map<string,string>();
    for(let i=0;i<paths.length;i+=500){
     if(!alive)return;
     const items=await getIndexItems(paths.slice(i,i+500));
     if(!alive)return;
     for(const item of items){if(typeof item.rating==='number')map.set(item.path,item.rating);if(item.releases?.length)postedMap.set(item.path,'✓ '+item.releases.map(r=>r.platform).join(', '));}
    }
    if(alive){setRatings(map);setPosted(postedMap);}
   }catch{/* keep the previous map on error */}
  };
  void load();
  const onChanged=()=>{void load(true);};
  window.addEventListener(INDEX_CHANGED,onChanged);
  return()=>{alive=false;window.removeEventListener(INDEX_CHANGED,onChanged);};
 },[native,visibleItems]);
 const [review,setReview]=useState<{items:MediaItem[];start:number}|null>(null);
 const blur=usePrivacyBlur();
 const openReview=(items:MediaItem[])=>{if(!items.length)return;const start=Math.max(0,items.findIndex(i=>i.path&&i.path===selected?.path));setReview({items,start});};
 const indexing=native&&(filtersOpen||!!query.trim());
 const scanning=useRef(false);
 const wanted=useRef('');wanted.current=indexing?folder:'';
 const [again,setAgain]=useState(0);
 const scan=async(rebuild=false)=>{
  if(!folder||scanning.current)return;
  scanning.current=true;setIndexBusy(true);setIndexNote(null);let cancelled=false;
  try{const report=await scanIndex(rebuild?[...new Set([folder,roots.output,roots.input].filter((p):p is string=>!!p))].slice(0,4):[folder],rebuild);
   cancelled=report.cancelled;
   if(cancelled)setIndexNote({text:t('media.index.cancelled'),error:false});
   else if(rebuild||report.failed||report.truncated)setIndexNote({text:t(report.truncated?'media.index.scanCut':'media.index.scanned',{count:report.scanned,failed:report.failed}),error:report.failed>0});}
  catch(e){setIndexNote({text:String(e),error:true});}
  finally{scanning.current=false;setIndexBusy(false);setProgress(null);setRevision(r=>r+1);}
  // Only one scan runs at a time: a folder opened meanwhile has its turn now.
  if(!cancelled&&wanted.current&&wanted.current!==folder)setAgain(n=>n+1);
 };
 // An incremental scan (unchanged files are skipped) each time the searched folder changes.
 useEffect(()=>{if(indexing&&folder)void scan();},[indexing,folder,again]); // eslint-disable-line react-hooks/exhaustive-deps
 useEffect(()=>{
  if(!indexing||!folder){setResult(null);return;}
  let alive=true;
  const timer=setTimeout(()=>{queryIndex(folder,query.trim(),{...filters,...(type!=='all'?{media:type}:{})}).then(r=>{if(alive)setResult(r);},e=>{if(alive){setResult(null);setIndexNote({text:String(e),error:true});}});},200);
  return()=>{alive=false;clearTimeout(timer);};
 },[indexing,folder,query,filters,type,revision]);
 useEffect(()=>{
  if(!native)return;
  const bump=()=>setRevision(r=>r+1);
  const events=[INDEX_CHANGED,'deas-media-relocated','deas-media-deleted','deas-media-restored'];
  events.forEach(e=>window.addEventListener(e,bump));
  let stop:(()=>void)|undefined,alive=true;
  try{listen<{done:number;total:number}>(INDEX_PROGRESS,e=>{if(scanning.current)setProgress(e.payload);}).then(u=>{if(alive)stop=u;else u();},()=>{});}catch{/* events unavailable */}
  return()=>{alive=false;events.forEach(e=>window.removeEventListener(e,bump));stop?.();};
 },[native]);
 const restore=async()=>{
  setAskRestore(false);setIndexBusy(true);setIndexNote(null);
  try{const report=await restoreIndex(t('media.index.restoreTitle'));
   if(report)setIndexNote({text:t('media.index.restored',{count:report.restored,unmatched:report.unmatched}),error:false});}
  catch(e){setIndexNote({text:String(e),error:true});}
  finally{setIndexBusy(false);setRevision(r=>r+1);}
 };
 useEffect(()=>{setStatus(null);},[selected?.path]);
 // TVE Finish's "Record release": select the exported file and bring its release editor into view (L-07 F5b).
 const [releaseFocus,setReleaseFocus]=useState(0);
 useEffect(()=>{
  const take=()=>{const path=takePendingRelease();if(!path)return;setSelected({name:path.split(/[\\/]/).at(-1)??path,path,src:toSrc(path),media:kindOf(path)});setReleaseFocus(n=>n+1);};
  take();window.addEventListener(OPEN_RELEASE,take);return()=>window.removeEventListener(OPEN_RELEASE,take);
 },[]);
 useEffect(()=>{if(!releaseFocus)return;const id=window.requestAnimationFrame(()=>document.querySelector<HTMLElement>('[data-media-release]')?.scrollIntoView?.({block:'nearest'}));return()=>window.cancelAnimationFrame(id);},[releaseFocus]);
 useEffect(()=>{
  const removed=(event:Event)=>{const paths=new Set((event as CustomEvent<MediaDeletion>).detail.deleted.map(normalizedMediaPath));setSelected(item=>item?.path&&paths.has(normalizedMediaPath(item.path))?null:item);};
  const moved=(event:Event)=>{const move=(event as CustomEvent<MediaRelocation>).detail;setSelected(item=>item?relocatedMediaItem(item,move):item);};
  window.addEventListener('deas-media-deleted',removed);window.addEventListener('deas-media-relocated',moved);
  return()=>{window.removeEventListener('deas-media-deleted',removed);window.removeEventListener('deas-media-relocated',moved);};
 },[]);
 const path=selected?.path;
 const owned=!!path&&under(path,roots.output)&&!under(path,roots.input);
 const exportClean=async()=>{
  if(!path||exporting)return;
  setExporting(true);setStatus(null);
  try{const saved=await exportWithoutMetadata(path,t('studio.run.exportClean.title'),{title:t('studio.run.exportClean.replaceTitle'),message:t('studio.run.exportClean.replaceMessage')});
   if(saved)setStatus({text:t('studio.run.exportClean.done',{path:saved.path}),error:false});}
  catch(e){setStatus({text:t('studio.run.exportClean.failed',{error:String(e)}),error:true});}
  finally{setExporting(false);}
 };
 // One list for the tile's right-click menu and the details pane (same rule as Studio's preview toolbar).
 const actions=(item:MediaItem):MediaAction[]=>item.path&&item.media==='video'?[{label:t('studio.tve.send'),hint:t('studio.tve.sendHint'),onClick:()=>{sendToTve(item);},blocked:isTauri()?undefined:t('studio.tve.sendNative')},{label:t('studio.tve.finish.send'),hint:t('studio.tve.finish.sendHint'),onClick:()=>{sendToTveFinish([item]);},blocked:isTauri()?undefined:t('studio.tve.sendNative')},{label:t('videoCompare.open'),hint:t('videoCompare.openHint'),onClick:()=>openVideoTool('compare',[item]),blocked:isTauri()?undefined:t('studio.tve.sendNative')}]:[];
 // Selection bar: the picked videos beside each other, on screen (exactly two) or as one new file.
 const videoTools=(items:MediaItem[]):MediaAction[]=>{const n=localVideos(items).length;return [
  {label:t('videoCompare.openTwo'),hint:t('videoCompare.openHint'),onClick:()=>openVideoTool('compare',items),blocked:n===2?undefined:t('videoCompare.pickTwo')},
  {label:t('videoAssembly.openMany',{count:n}),hint:t('videoAssembly.openHint'),onClick:()=>openVideoTool('assemble',items),blocked:n>=ASSEMBLY_MIN&&n<=ASSEMBLY_MAX?undefined:t('videoAssembly.pickSome')}];};
 const reveal=()=>{if(path)invoke('native_media_reveal',{path}).catch(e=>setStatus({text:String(e),error:true}));};
 return <section className="library-media" data-library-media aria-label={t('downloads.view.media')}>
  <div className="library-media-browser">
   <MediaPanel selected={selected} onSelect={setSelected} roots={roots} ratings={ratings} marks={posted} controls={{query,onQuery:setQuery,sort:sort==='rating'&&!native?'date':sort,onSort:setSort,view,onView:setView,type,onType:setType,sorts:native?['date','name','size','rating']:undefined}} actions={actions}
    filter={indexing?'':query} indexed={indexing?result?.entries??NONE:null} onFolder={setFolder} onVisible={items=>setVisibleItems(old=>sameItems(old,items)?old:items)}
    selectionActions={items=>native?[{label:t('media.index.bulk',{count:items.length}),hint:t('media.index.bulkHint'),onClick:()=>setBulk(items.map(i=>i.path!)),blocked:items.length?undefined:t('media.index.bulkNone')},{label:t('media.review.selected',{count:items.length}),hint:t('media.review.hint'),onClick:()=>openReview(items),blocked:items.length?undefined:t('media.index.bulkNone')},{label:t('studio.tve.finish.sendMany',{count:items.filter(i=>i.media==='video').length}),hint:t('studio.tve.finish.sendHint'),onClick:()=>{sendToTveFinish(items);},blocked:items.some(i=>i.media==='video')?undefined:t('studio.tve.finish.noVideos')},...videoTools(items)]:[]}
    bar={indexing&&<IndexBar result={result} filters={filters} onFilters={setFilters} progress={progress} busy={indexBusy} note={indexNote}
     onRescan={()=>void scan()} onRebuild={()=>void scan(true)} onRestore={()=>setAskRestore(true)} onCancel={()=>void cancelIndexScan()}/>}
    toolbar={native&&<><button type="button" className="wb-dock-action" data-media-trash-open onClick={()=>setTrashOpen(true)}>{t('media.trash.recent')}</button>
     <button type="button" className="wb-dock-action" data-media-review disabled={!visibleItems.length} title={t('media.review.hint')} onClick={()=>openReview(visibleItems)}>{t('media.review.open')}</button>
     <button type="button" className="wb-dock-action" data-media-compare title={t('videoCompare.openHint')} onClick={()=>openVideoTool('compare',selected?[selected]:[])}>{t('videoCompare.open')}</button>
     <button type="button" className="wb-dock-action" data-media-assemble title={t('videoAssembly.openHint')} onClick={()=>openVideoTool('assemble',selected?[selected]:[])}>{t('videoAssembly.open')}</button>
     <button type="button" className="wb-dock-action" data-media-blur aria-pressed={blur} title={t('media.review.blurHint')} onClick={()=>setPrivacyBlur(!blur)}>{t('media.review.blur')}</button>
     <button type="button" className="wb-dock-action" data-media-filters aria-pressed={filtersOpen} title={t('media.index.filtersHint')} onClick={()=>{if(filtersOpen)setFilters({});setFiltersOpen(!filtersOpen);}}>{t('media.index.filters')}</button></>}/>
   {!indexing&&indexNote&&<p className={indexNote.error?'media-error':'media-help'} role={indexNote.error?'alert':'status'}>{indexNote.text}</p>}
   {trashOpen&&<RecentlyDeleted onClose={()=>setTrashOpen(false)}/>}
   {review&&<MediaReview items={review.items} start={review.start} roots={roots} onClose={last=>{setReview(null);if(last?.path)setSelected(last);}}/>}
   {bulk&&<IndexBulkDialog paths={bulk} onDone={message=>{setBulk(null);if(message)setIndexNote(message);}}/>}
   {askRestore&&<ConfirmDialog focusCancel message={<><strong>{t('media.index.restoreTitle')}</strong><br/>{t('media.index.restoreWarning')}</>} onDone={ok=>{if(ok)void restore();else setAskRestore(false);}}/>}
  </div>
  <aside className={`library-media-details${blur?' is-blurred':''}`} data-library-media-details aria-label={t('library.media.details')}>
   {!selected?<p className="media-help">{t('library.media.pick')}</p>:<>
    <h3 className="library-media-name" title={path??selected.name}>{selected.name}</h3>
    {path?<MoviePlayer key={`player:${path}`} path={path} media={selected.media} toSrc={toSrc} label={selected.name}/>
     :selected.media==='image'?<img className="library-media-still" src={selected.src} alt={selected.name}/>:<p className="media-help">{t('studio.run.metadata.native')}</p>}
    {path&&isTauri()&&<div className="library-media-actions" role="group" aria-label={t('library.media.actions')}>
     {owned&&<StarMediaButton item={selected} onMoved={setSelected}/>}
     {actions(selected).map(a=><button key={a.label} type="button" className="wb-dock-action" data-media-action disabled={!!a.blocked} title={a.blocked||a.hint} onClick={a.onClick}>{a.label}</button>)}
     <button type="button" className="wb-dock-action" data-library-media-reveal onClick={reveal}>{revealLabel(t('media.reveal'))}</button>
     <button type="button" className="wb-dock-action" data-library-media-export disabled={!owned||exporting} title={owned?t('studio.run.exportClean.hint'):t('library.media.exportOwned')} onClick={()=>void exportClean()}>{t('studio.run.exportClean.label')}</button>
    </div>}
    {status&&<p className={status.error?'media-error':'media-help'} role={status.error?'alert':'status'}>{status.text}</p>}
    {path&&native&&<IndexDetails key={`index:${path}`} path={path} onOpen={openPath=>setSelected({name:openPath.split(/[\\/]/).at(-1)??openPath,path:openPath,src:toSrc(openPath),media:kindOf(openPath)})}/>}
    <GenerationMetadata job={null} media={selected}/>
   </>}
  </aside>
 </section>;
}
