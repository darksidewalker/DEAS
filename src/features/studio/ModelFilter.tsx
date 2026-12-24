import {useState} from 'react';
import {useI18n} from '../../i18n/I18nProvider';

/** The dock search's substring idea reused by the model pickers: trimmed, case-insensitive, empty query matches everything. */
export const modelFilterMatch=(name:string,query:string)=>{const q=query.trim().toLowerCase();return !q||name.toLowerCase().includes(q);};
/** One filter query per picker; the input sits immediately before its select and never changes the select itself. */
export function useModelFilter(){const [query,setQuery]=useState('');return [query,setQuery] as const;}
/** The search input rendered before a model picker; `attr` is its data-* anchor (data-model-filter, data-sam-video-filter, data-face-refine-filter). */
export function ModelFilterInput({attr,value,onQuery}:{attr:string;value:string;onQuery:(query:string)=>void}){
 const {t}=useI18n();
 const label=t('studio.run.checkpointFilter');
 return <input type="search" className="wb-model-filter" aria-label={label} placeholder={label} value={value} onChange={e=>onQuery(e.target.value)} {...{[attr]:''}}/>;
}