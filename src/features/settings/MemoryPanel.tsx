import { useEffect, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { freeMemoryNow, memoryWordsOf, type MemoryWords } from '../../lib/memory';

/** Backend → Memory: the standing memory words (guard file in app data, so no environment is needed) and a Free now button. */
export function MemoryPanel(){
 const {t}=useI18n();
 const native=isTauri();
 const [saved,setSaved]=useState<MemoryWords|null>(null);
 const [draft,setDraft]=useState<MemoryWords|null>(null);
 const [busy,setBusy]=useState(false);
 const [freeing,setFreeing]=useState(false);
 const [message,setMessage]=useState('');
 const [error,setError]=useState('');
 const live=useRef(true);
 useEffect(()=>{
  live.current=true;
  if(!native){const words=memoryWordsOf(null);setSaved(words);setDraft(words);return()=>{live.current=false;};}
  void invoke<Partial<Record<keyof MemoryWords,unknown>>>('native_agent_guard_read').then(raw=>{if(!live.current)return;const words=memoryWordsOf(raw);setSaved(words);setDraft(words);},e=>{if(live.current)setError(String(e));});
  return()=>{live.current=false;};
 },[native]);
 const changed=saved&&draft?(Object.keys(draft) as (keyof MemoryWords)[]).filter(k=>draft[k]!==saved[k]):[];
 const apply=async()=>{
  if(!draft||!changed.length)return;
  setBusy(true);setError('');setMessage('');
  try{
   const answer=await invoke<{guard?:Partial<Record<keyof MemoryWords,unknown>>}>('native_memory_write',{patch:Object.fromEntries(changed.map(k=>[k,draft[k]]))});
   if(!live.current)return;
   const words=memoryWordsOf(answer?.guard??draft);setSaved(words);setDraft(words);setMessage(t('memory.saved'));
  }catch(e){if(live.current)setError(String(e));}finally{if(live.current)setBusy(false);}
 };
 const free=async()=>{
  setFreeing(true);setError('');setMessage('');
  const problem=await freeMemoryNow();
  if(!live.current)return;
  setFreeing(false);
  if(problem)setError(t('memory.freeFailed',{error:problem}));else setMessage(t('memory.freed'));
 };
 const check=(key:keyof MemoryWords,label:string,help:string)=>draft&&<>
  <label className="download-check" data-memory-check={key}><input type="checkbox" checked={draft[key]} disabled={!native||busy} onChange={e=>setDraft({...draft,[key]:e.target.checked})}/><span>{label}</span></label>
  <p className="aio-help">{help}</p>
 </>;
 return <section className="aio-detail memory-panel" aria-label={t('memory.title')}>
  <h3>{t('memory.title')}</h3>
  <p className="aio-help">{t('memory.help')}</p>
  <fieldset className="startup-group" data-memory-section="now"><legend>{t('memory.now')}</legend>
   <div className="aio-actions"><button type="button" data-memory-free disabled={!native||freeing} onClick={()=>void free()}>{t('memory.freeNow')}</button></div>
   <p className="aio-help">{t('memory.freeNowHelp')}</p>
  </fieldset>
  {!draft&&!error&&<p className="aio-help">{t('memory.loading')}</p>}
  {draft&&<fieldset className="startup-group" data-memory-section="auto"><legend>{t('memory.auto')}</legend>
   {check('freeOnRenderComplete',t('agentApi.freeOnRenderComplete'),t('memory.freeOnRenderCompleteHelp'))}
   {check('freeOnQueueEnd',t('agentApi.freeOnQueueEnd'),t('memory.freeOnQueueEndHelp'))}
   {check('ramWatchdog',t('memory.ramWatchdog'),t('memory.ramWatchdogHelp'))}
   <div className="aio-actions"><button type="button" className="aio-confirm-button" data-memory-apply disabled={!native||busy||!changed.length} onClick={()=>void apply()}>{t('memory.apply')}</button></div>
  </fieldset>}
  {message&&<p className="aio-help" role="status">{message}</p>}
  {error&&<p className="aio-error" role="alert">{error}</p>}
 </section>;
}
