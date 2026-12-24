import { useEffect, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { relocatedMediaItem, sameMediaPath, starMedia, type MediaItem, type MediaRelocation } from '../../lib/media';

/** Per-file action; pass no path for remote/blob previews so they explicitly remain unavailable. */
export function StarMediaButton({item,onMoved}:{item:MediaItem;onMoved?:(item:MediaItem)=>void}) {
 const {t}=useI18n();
 const [status,setStatus]=useState<{starred:boolean;unavailable:string|null}|null>(null);
 const [pending,setPending]=useState(false);
 const [error,setError]=useState('');
 const lock=useRef(false);
 const scope=useRef<object|null>(null);
 useEffect(()=>{
  scope.current={};lock.current=false;setPending(false);
  return()=>{scope.current=null;};
 },[item.path]);
 useEffect(()=>{
  let alive=true;let retry:ReturnType<typeof setTimeout>|undefined;setStatus(null);setError('');
  if(!isTauri()||!item.path){setStatus({starred:false,unavailable:t('media.star.external')});return;}
  const refresh=()=>invoke<{starred:boolean;unavailable:string|null}>('native_media_star_status',{path:item.path}).then(s=>{if(!alive)return;if(typeof s?.starred!=='boolean'||!(s.unavailable===null||typeof s.unavailable==='string'))throw new Error('Invalid native star availability');setStatus(s);
   // shortcut: native admission has no reason code; use one if the status contract gains it.
   if(s.unavailable==='Wait for native generation to finish before moving media')retry=setTimeout(()=>void refresh(),1000);
  }).catch(e=>{if(!alive)return;void invoke('native_media_star_notice').catch(()=>{});setStatus({starred:false,unavailable:String(e)});});
  void refresh();
  return()=>{alive=false;clearTimeout(retry);};
 },[item.path,t]);
 useEffect(()=>{
  const moved=(event:Event)=>{const move=(event as CustomEvent<MediaRelocation>).detail;if(sameMediaPath(move.oldPath,item.path)){setStatus({starred:move.starred??true,unavailable:null});onMoved?.(relocatedMediaItem(item,move));}};
  window.addEventListener('deas-media-relocated',moved);return()=>window.removeEventListener('deas-media-relocated',moved);
 },[item,onMoved]);
 const star=async()=>{
  const current=scope.current;
  if(!current||lock.current||!item.path||!status||status.unavailable)return;
  const unstar=status.starred;
  lock.current=true;setPending(true);setError('');
  try{await starMedia(item.path,unstar);if(scope.current===current)setStatus({starred:!unstar,unavailable:null});}
  catch(e){void Promise.resolve(invoke('native_media_star_notice')).catch(()=>{});if(scope.current===current)setError(String(e));}
  finally{if(scope.current===current){lock.current=false;setPending(false);}}
 };
 const label=t(status?.starred?(status.unavailable?'media.starred':'media.unstar'):'media.star',{name:item.name});
 const reason=error||status?.unavailable||(!status?t('media.star.checking'):'');
 return <span className="media-star-control" title={reason||label}>
  <button type="button" className="media-star" aria-label={label} title={reason||label} aria-description={reason||undefined} aria-pressed={status?.starred??false} disabled={pending||!status||!!status.unavailable} onClick={e=>{e.stopPropagation();void star();}}>{status?.starred?'★':'☆'}</button>
  {reason&&<span className="media-star-reason" role={error?'alert':undefined}>{reason}</span>}
 </span>;
}
