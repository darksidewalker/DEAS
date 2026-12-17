import { useEffect, useRef, useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import '../../components/confirmDialog.css';

/** Mirrors the native folder-name rule so obvious mistakes are caught before the request. */
export const validFolderName=(name:string)=>{
 const reserved=name.split('.')[0].toUpperCase();
 return !!name&&name.length<=120&&!name.startsWith('.')&&!/[.\s]$/.test(name)&&name.trim()===name&&!/[\\/:*?"<>|\x00-\x1f]/.test(name)&&!/^(CON|PRN|AUX|NUL|COM\d|LPT\d)$/.test(reserved);
};

/** One folder name (new or rename). A real <dialog> so it stays above the Linux native video surface. */
export function FolderNameDialog({title,initial='',onDone}:{title:string;initial?:string;onDone:(name:string|null)=>void}){
 const {t}=useI18n();const dialog=useRef<HTMLDialogElement>(null);
 const [name,setName]=useState(initial);
 useEffect(()=>{dialog.current?.showModal();},[]);
 const ok=validFolderName(name)&&name!==initial;
 return <dialog ref={dialog} className="confirm-dialog" data-folder-dialog aria-label={title} onCancel={e=>{e.preventDefault();onDone(null);}}>
  <form method="dialog" onSubmit={e=>{e.preventDefault();if(ok)onDone(name);}}>
   <p><strong>{title}</strong></p>
   <label className="media-dialog-field">{t('media.folder.name')}<input autoFocus value={name} maxLength={120} onChange={e=>setName(e.target.value)} aria-invalid={!!name&&!validFolderName(name)}/></label>
   {name&&!validFolderName(name)&&<p className="media-help" role="status">{t('media.folder.invalid')}</p>}
   <div className="confirm-actions"><button type="submit" className="wb-dock-action" data-confirm-dialog disabled={!ok}>{t('app.confirm')}</button><button type="button" className="wb-dock-action" onClick={()=>onDone(null)}>{t('app.cancel')}</button></div>
  </form>
 </dialog>;
}

export interface FolderChoice {path:string;label:string}
/** Destination for the selected files: a known folder plus an optional new subfolder inside it. */
export function MoveDialog({count,folders,initial,onDone}:{count:number;folders:FolderChoice[];initial?:string;onDone:(choice:{folder:string;create:string}|null)=>void}){
 const {t}=useI18n();const dialog=useRef<HTMLDialogElement>(null);
 const [folder,setFolder]=useState(initial&&folders.some(f=>f.path===initial)?initial:folders[0]?.path??'');
 const [create,setCreate]=useState('');
 useEffect(()=>{dialog.current?.showModal();},[]);
 const ok=!!folder&&(!create||validFolderName(create));
 return <dialog ref={dialog} className="confirm-dialog" data-move-dialog aria-label={t('media.move.title',{count})} onCancel={e=>{e.preventDefault();onDone(null);}}>
  <form method="dialog" onSubmit={e=>{e.preventDefault();if(ok)onDone({folder,create});}}>
   <p><strong>{t('media.move.title',{count})}</strong><br/>{t('media.move.hint')}</p>
   <label className="media-dialog-field">{t('media.move.folder')}<select value={folder} onChange={e=>setFolder(e.target.value)}>{folders.map(f=><option key={f.path} value={f.path} title={f.path}>{f.label}</option>)}</select></label>
   <label className="media-dialog-field">{t('media.move.newFolder')}<input value={create} maxLength={120} onChange={e=>setCreate(e.target.value)} aria-invalid={!!create&&!validFolderName(create)}/></label>
   {create&&!validFolderName(create)&&<p className="media-help" role="status">{t('media.folder.invalid')}</p>}
   <div className="confirm-actions"><button type="submit" className="wb-dock-action" data-confirm-dialog disabled={!ok}>{t('media.move.confirm')}</button><button type="button" className="wb-dock-action" onClick={()=>onDone(null)}>{t('app.cancel')}</button></div>
  </form>
 </dialog>;
}
