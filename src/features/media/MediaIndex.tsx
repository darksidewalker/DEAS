import { useEffect, useRef, useState } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { getIndexItems, INDEX_CHANGED, indexFacets, parseTags, setIndexItems, type IndexBucket, type IndexChange, type IndexFacet, type IndexFilters, type IndexItem, type IndexResult } from '../../lib/mediaIndex';
import '../../components/confirmDialog.css';

const stars=(n:number)=>'★'.repeat(n);
const baseName=(name:string)=>(name.split(/[\\/]/).at(-1)??name).replace(/\.(safetensors|gguf|ckpt|pt|pth|bin)$/i,'');

/** Rating, tags and notes of one file (Library → Media details). Every change is one explicit native write. */
export function IndexDetails({path}:{path:string}){
 const {t}=useI18n();
 const [item,setItem]=useState<IndexItem|null>(null);
 const [tags,setTags]=useState(''),[notes,setNotes]=useState('');
 const [busy,setBusy]=useState(false),[error,setError]=useState('');
 const revision=useRef(0);
 // Unsaved notes survive rating/tag changes and outside refreshes; only a notes save replaces them.
 const shown=useRef<{saved:string;text:string}>({saved:'',text:''});shown.current.text=notes;
 const update=(next:IndexItem,notesChanged:boolean)=>{const dirty=shown.current.text.trim()!==shown.current.saved;shown.current.saved=next.notes;setItem(next);if(notesChanged||!dirty)setNotes(next.notes);};
 useEffect(()=>{
  let alive=true;shown.current={saved:'',text:''};
  const load=()=>{const mine=++revision.current;getIndexItems([path]).then(([next])=>{if(alive&&mine===revision.current)update(next,false);},e=>{if(alive)setError(String(e));});};
  setItem(null);setNotes('');setError('');setTags('');load();
  const changed=(event:Event)=>{const paths=(event as CustomEvent<{paths:string[]}>).detail?.paths??[];if(!paths.length||paths.includes(path))load();};
  window.addEventListener(INDEX_CHANGED,changed);
  return()=>{alive=false;window.removeEventListener(INDEX_CHANGED,changed);};
 },[path]);
 const apply=async(change:Omit<IndexChange,'paths'>)=>{
  setBusy(true);setError('');
  try{const [next]=await setIndexItems({paths:[path],...change});revision.current++;update(next,change.notes!==undefined);}
  catch(e){setError(String(e));}
  finally{setBusy(false);}
 };
 const addTags=()=>{const add=parseTags(tags);if(add.length){setTags('');void apply({addTags:add});}};
 const rating=item?.rating??0;
 return <section className="media-index-details" data-media-index-details aria-label={t('media.index.title')}>
  <div className="media-rating" role="group" aria-label={t('media.index.rating')}>
   {[1,2,3,4,5].map(n=><button key={n} type="button" data-media-rate={n} aria-pressed={rating>=n} disabled={busy||!item} title={t(rating===n?'media.index.clearRating':'media.index.rate',{count:n})} aria-label={t(rating===n?'media.index.clearRating':'media.index.rate',{count:n})} onClick={()=>void apply({rating:rating===n?0:n})}>★</button>)}
   <span className="media-help">{rating?t('media.index.rated',{count:rating}):t('media.index.unrated')}</span>
  </div>
  {!!item?.tags.length&&<ul className="media-tags" aria-label={t('media.index.tags')}>{item.tags.map(tag=><li key={tag}><span>{tag}</span><button type="button" aria-label={t('media.index.removeTag',{tag})} disabled={busy} onClick={()=>void apply({removeTags:[tag]})}>×</button></li>)}</ul>}
  <form className="media-tag-add" onSubmit={e=>{e.preventDefault();addTags();}}>
   <input value={tags} maxLength={400} disabled={busy||!item} aria-label={t('media.index.addTag')} placeholder={t('media.index.addTagHint')} onChange={e=>setTags(e.target.value)}/>
   <button type="submit" className="wb-dock-action" disabled={busy||!item||!parseTags(tags).length}>{t('media.index.add')}</button>
  </form>
  <label className="media-notes"><span>{t('media.index.notes')}</span><textarea value={notes} rows={3} maxLength={8192} disabled={busy||!item} onChange={e=>setNotes(e.target.value)}/></label>
  {item&&notes.trim()!==item.notes&&<button type="button" className="wb-dock-action" data-media-notes-save disabled={busy} onClick={()=>void apply({notes})}>{t('media.index.saveNotes')}</button>}
  {error&&<p className="media-error" role="alert">{error}</p>}
 </section>;
}

/** Rating and tags for every picked file at once; untouched fields stay as they are. */
export function IndexBulkDialog({paths,onDone}:{paths:string[];onDone:(message:{text:string;error:boolean}|null)=>void}){
 const {t}=useI18n();const dialog=useRef<HTMLDialogElement>(null);
 const [rating,setRating]=useState('keep'),[add,setAdd]=useState(''),[remove,setRemove]=useState('');
 const [busy,setBusy]=useState(false),[error,setError]=useState('');
 useEffect(()=>{dialog.current?.showModal();},[]);
 const change:Omit<IndexChange,'paths'>={...(rating!=='keep'?{rating:Number(rating)}:{}),...(parseTags(add).length?{addTags:parseTags(add)}:{}),...(parseTags(remove).length?{removeTags:parseTags(remove)}:{})};
 const ok=Object.keys(change).length>0&&!busy;
 const submit=async()=>{
  setBusy(true);setError('');
  try{await setIndexItems({paths,...change});onDone({text:t('media.index.bulkDone',{count:paths.length}),error:false});}
  catch(e){setError(String(e));setBusy(false);}
 };
 return <dialog ref={dialog} className="confirm-dialog" data-media-index-bulk aria-label={t('media.index.bulkTitle',{count:paths.length})} onCancel={e=>{e.preventDefault();if(!busy)onDone(null);}}>
  <form method="dialog" onSubmit={e=>{e.preventDefault();if(ok)void submit();}}>
   <p><strong>{t('media.index.bulkTitle',{count:paths.length})}</strong><br/>{t('media.index.bulkHelp')}</p>
   <label className="media-dialog-field">{t('media.index.rating')}<select value={rating} onChange={e=>setRating(e.target.value)}>
    <option value="keep">{t('media.index.keep')}</option><option value="0">{t('media.index.clear')}</option>{[5,4,3,2,1].map(n=><option key={n} value={n}>{stars(n)}</option>)}</select></label>
   <label className="media-dialog-field">{t('media.index.addTags')}<input value={add} maxLength={400} placeholder={t('media.index.addTagHint')} onChange={e=>setAdd(e.target.value)}/></label>
   <label className="media-dialog-field">{t('media.index.removeTags')}<input value={remove} maxLength={400} placeholder={t('media.index.addTagHint')} onChange={e=>setRemove(e.target.value)}/></label>
   {error&&<p className="media-error" role="alert">{error}</p>}
   <div className="confirm-actions"><button type="submit" className="wb-dock-action" data-confirm-dialog disabled={!ok}>{t('media.index.apply')}</button><button type="button" className="wb-dock-action" disabled={busy} onClick={()=>onDone(null)}>{t('app.cancel')}</button></div>
  </form>
 </dialog>;
}

export interface IndexBarProps {
 result:IndexResult|null;filters:IndexFilters;onFilters:(filters:IndexFilters)=>void;
 progress:{done:number;total:number}|null;busy:boolean;
 onRescan:()=>void;onRebuild:()=>void;onRestore:()=>void;onCancel:()=>void;
 note:{text:string;error:boolean}|null;
}
/** Facet filters with counts for the current folder and below; each facet counts without its own filter. */
export function IndexBar({result,filters,onFilters,progress,busy,onRescan,onRebuild,onRestore,onCancel,note}:IndexBarProps){
 const {t}=useI18n();
 const label=(facet:IndexFacet,value:string)=>facet==='review'?t(value?'media.review.kept':'media.review.unreviewed'):facet==='family'?(value||t('media.index.unknown')):facet==='rating'?(value==='0'?t('media.index.unrated'):stars(Number(value))):facet==='model'||facet==='lora'?baseName(value):value;
 const choose=(facet:IndexFacet,value:string)=>{const next={...filters};if(value==='')delete next[facet];else (next as Record<string,string|number>)[facet]=facet==='rating'?Number(value):value;onFilters(next);};
 const active=indexFacets.some(f=>filters[f]!==undefined);
 return <div className="media-index-bar" data-media-index-bar role="group" aria-label={t('media.index.filters')}>
  {indexFacets.map(facet=>{
   const buckets:IndexBucket[]=result?.facets[facet]??[];const current=filters[facet]===undefined?'':String(filters[facet]);
   const options=current&&!buckets.some(b=>b.value===current)?[...buckets,{value:current,count:0}]:buckets;
   return <label key={facet} className="media-index-facet"><span>{t(`media.index.facet.${facet}`)}</span>
    <select data-media-facet={facet} value={current} disabled={!result&&!current} onChange={e=>choose(facet,e.target.value)}>
     <option value="">{t('media.index.any')}</option>
     {options.map(b=><option key={b.value} value={b.value} title={b.value}>{`${label(facet,b.value)} (${b.count})`}</option>)}
    </select></label>;
  })}
  {active&&<button type="button" className="wb-dock-action" data-media-index-clear onClick={()=>onFilters({})}>{t('media.index.clearFilters')}</button>}
  <span className="media-index-actions">
   {progress?<><span className="media-help" role="status">{t('media.index.scanning',{done:progress.done,total:progress.total})}</span><button type="button" className="wb-dock-action" onClick={onCancel}>{t('app.cancel')}</button></>
    :<><button type="button" className="wb-dock-action" data-media-index-rescan disabled={busy} title={t('media.index.rescanHint')} onClick={onRescan}>{t('media.index.rescan')}</button>
     <button type="button" className="wb-dock-action" data-media-index-rebuild disabled={busy} title={t('media.index.rebuildHint')} onClick={onRebuild}>{t('media.index.rebuild')}</button>
     <button type="button" className="wb-dock-action" data-media-index-restore disabled={busy} title={t('media.index.restoreHint')} onClick={onRestore}>{t('media.index.restore')}</button></>}
  </span>
  {result&&<span className="media-help" data-media-index-total>{t(result.truncated?'media.index.totalCut':'media.index.total',{count:result.total,shown:result.entries.length})}</span>}
  {note&&<p className={note.error?'media-error':'media-help'} role={note.error?'alert':'status'}>{note.text}</p>}
 </div>;
}
