import { useEffect, useState } from 'react';
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { MediaPanel } from './MediaPanel';
import { mediaTypes, mediaViews, type MediaAction, type MediaRoots, type MediaSort, type MediaType, type MediaView } from './MediaLibrary';
import { StarMediaButton } from './StarMediaButton';
import { MoviePlayer } from '../wizards/MoviePlayer';
import { RecentlyDeleted } from './RecentlyDeleted';
import { GenerationMetadata } from '../studio/GenerationMetadata';
import { exportWithoutMetadata, normalizedMediaPath, sendToTve, relocatedMediaItem, type MediaDeletion, type MediaItem, type MediaRelocation } from '../../lib/media';
import { oneOf, usePref } from '../../lib/preferences';
import './libraryMedia.css';

const under=(path:string,root?:string)=>!!root&&(normalizedMediaPath(path)===normalizedMediaPath(root)||normalizedMediaPath(path).startsWith(normalizedMediaPath(root)+'/'));
const toSrc=(path:string)=>isTauri()?convertFileSrc(path):path;

/** Library → Media: the shared Media browser at full size plus a details pane for the picked file.
 *  Browsing never uploads, moves or runs anything; star, export and delete stay explicit native actions. */
export function LibraryMedia({roots}:{roots:MediaRoots}){
 const {t}=useI18n();
 const [selected,setSelected]=useState<MediaItem|null>(null);
 const [query,setQuery]=useState('');
 const [sort,setSort]=usePref<MediaSort>('library.media.sort','date',oneOf('date','name','size'));
 const [view,setView]=usePref<MediaView>('library.media.view','thumbs',oneOf(...mediaViews));
 const [type,setType]=usePref<MediaType>('library.media.type','all',oneOf(...mediaTypes));
 const [status,setStatus]=useState<{text:string;error:boolean}|null>(null);
 const [exporting,setExporting]=useState(false);
 const [trashOpen,setTrashOpen]=useState(false);
 useEffect(()=>{setStatus(null);},[selected?.path]);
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
 const actions=(item:MediaItem):MediaAction[]=>item.path&&item.media==='video'?[{label:t('studio.tve.send'),hint:t('studio.tve.sendHint'),onClick:()=>{sendToTve(item);},blocked:isTauri()?undefined:t('studio.tve.sendNative')}]:[];
 const reveal=()=>{if(path)invoke('native_media_reveal',{path}).catch(e=>setStatus({text:String(e),error:true}));};
 return <section className="library-media" data-library-media aria-label={t('downloads.view.media')}>
  <div className="library-media-browser">
   <MediaPanel selected={selected} onSelect={setSelected} roots={roots} controls={{query,onQuery:setQuery,sort,onSort:setSort,view,onView:setView,type,onType:setType}} actions={actions}
    toolbar={isTauri()&&<button type="button" className="wb-dock-action" data-media-trash-open onClick={()=>setTrashOpen(true)}>{t('media.trash.recent')}</button>}/>
   {trashOpen&&<RecentlyDeleted onClose={()=>setTrashOpen(false)}/>}
  </div>
  <aside className="library-media-details" data-library-media-details aria-label={t('library.media.details')}>
   {!selected?<p className="media-help">{t('library.media.pick')}</p>:<>
    <h3 className="library-media-name" title={path??selected.name}>{selected.name}</h3>
    {path?<MoviePlayer key={path} path={path} media={selected.media} toSrc={toSrc} label={selected.name}/>
     :selected.media==='image'?<img className="library-media-still" src={selected.src} alt={selected.name}/>:<p className="media-help">{t('studio.run.metadata.native')}</p>}
    {path&&isTauri()&&<div className="library-media-actions" role="group" aria-label={t('library.media.actions')}>
     {owned&&<StarMediaButton item={selected} onMoved={setSelected}/>}
     {actions(selected).map(a=><button key={a.label} type="button" className="wb-dock-action" data-media-action disabled={!!a.blocked} title={a.blocked||a.hint} onClick={a.onClick}>{a.label}</button>)}
     <button type="button" className="wb-dock-action" data-library-media-reveal onClick={reveal}>{t('media.reveal')}</button>
     <button type="button" className="wb-dock-action" data-library-media-export disabled={!owned||exporting} title={owned?t('studio.run.exportClean.hint'):t('library.media.exportOwned')} onClick={()=>void exportClean()}>{t('studio.run.exportClean.label')}</button>
    </div>}
    {status&&<p className={status.error?'media-error':'media-help'} role={status.error?'alert':'status'}>{status.text}</p>}
    <GenerationMetadata job={null} media={selected}/>
   </>}
  </aside>
 </section>;
}
