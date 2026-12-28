import { webHost } from '../../lib/host';
import { useEffect, useRef, useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { listTrash, openTrash, restoreTrash, type TrashEntry } from '../../lib/media';
import '../../components/confirmDialog.css';

const nameOf=(path:string)=>path.split(/[\\/]/).at(-1)??path;

/** Input/Output media in the OS trash. Restore puts files back (Linux); emptying the trash stays with the OS/user. */
export function RecentlyDeleted({onClose}:{onClose:()=>void}){
 const {t,locale}=useI18n();const dialog=useRef<HTMLDialogElement>(null);
 const [listing,setListing]=useState<{supported:boolean;entries:TrashEntry[]}|null>(null);
 const [picked,setPicked]=useState<Set<string>>(()=>new Set());
 const [busy,setBusy]=useState(false);
 const [status,setStatus]=useState<{text:string;error:boolean}|null>(null);
 const load=()=>listTrash().then(setListing,e=>{setListing({supported:false,entries:[]});setStatus({text:String(e),error:true});});
 useEffect(()=>{dialog.current?.showModal();void load();},[]); // eslint-disable-line react-hooks/exhaustive-deps
 const toggle=(id:string)=>setPicked(old=>{const next=new Set(old);if(next.has(id))next.delete(id);else next.add(id);return next;});
 const restore=async()=>{
  setBusy(true);setStatus(null);
  try{const report=await restoreTrash([...picked]);
   setPicked(new Set(report.failed));
   setStatus(report.failed.length?{text:[t('media.trash.restored',{count:report.restored.length}),t('media.trash.restoreFailed',{count:report.failed.length}),...report.errors].join('\n'),error:true}:{text:t('media.trash.restored',{count:report.restored.length}),error:false});
   await load();
  }catch(e){setStatus({text:String(e),error:true});}
  finally{setBusy(false);}
 };
 const when=(value:string)=>{const date=new Date(value);return Number.isFinite(date.getTime())?date.toLocaleString(locale):value;};
 return <dialog ref={dialog} className="confirm-dialog media-trash-dialog" data-recently-deleted aria-label={t('media.trash.title')} onCancel={e=>{e.preventDefault();onClose();}}>
  <p><strong>{t('media.trash.title')}</strong><br/>{t('media.trash.help')}</p>
  {!listing?<p className="media-help" role="status">{t('media.trash.loading')}</p>
   :!listing.supported?<p className="media-help">{t('media.trash.windows')}</p>
   :!listing.entries.length?<p className="media-help">{t('media.trash.empty')}</p>
   :<ul className="media-trash-list" aria-label={t('media.trash.title')}>{listing.entries.map(entry=><li key={entry.id}>
     <label title={entry.original}><span className="media-trash-name">{nameOf(entry.original)}</span><small>{when(entry.deleted)}</small>
      <input type="checkbox" aria-label={t('media.trash.pick',{name:nameOf(entry.original)})} checked={picked.has(entry.id)} disabled={busy} onChange={()=>toggle(entry.id)}/></label></li>)}</ul>}
  {status&&<p className={status.error?'media-error':'media-help'} role={status.error?'alert':'status'} style={{whiteSpace:'pre-line'}}>{status.text}</p>}
  <div className="confirm-actions">
   {listing?.supported&&<button type="button" className="wb-dock-action" data-trash-restore disabled={busy||!picked.size} onClick={()=>void restore()}>{t('media.trash.restore',{count:picked.size})}</button>}
   {!webHost&&<button type="button" className="wb-dock-action" data-trash-open onClick={()=>void openTrash().catch(e=>setStatus({text:String(e),error:true}))}>{t('media.trash.open')}</button>}
   <button type="button" className="wb-dock-action" onClick={onClose}>{t('media.trash.close')}</button>
  </div>
 </dialog>;
}
