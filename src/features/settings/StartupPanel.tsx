import { useEffect, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useI18n } from '../../i18n/I18nProvider';
import { generationActive } from '../../lib/jobs';
import { NumberField } from '../../components/NumberField';

/** Native `deas-startup.json`: allowlisted ComfyUI launch flags (validated again natively). */
export interface Startup { preset?:Preset; flags:string[]; fast:string[]; reserveVram?:number; cacheLru?:number; disablePartnerNodes?:boolean }
const presetIds=['speed','compatibility','off'] as const;
type Preset=typeof presetIds[number];
const attention=['--use-pytorch-cross-attention','--use-ck-attention','--use-sage-attention','--use-flash-attention','--use-split-cross-attention','--use-quad-cross-attention'];
/**
 * Sage on AMD stays out of the picker (owner decision 2026-12-08): the RDNA4 community wheel
 * measured about Comfy Kitchen speed on this card. Flip to `true` to offer it; the native
 * allowlist and package check already accept `--use-sage-attention` once the wheel is installed.
 */
const AMD_SAGE_OFFERED=false;
/** AMD advice shown in the panel; evidence and links live in docs/BACKEND.md "AMD speed advice". */
const amdAdvice=['speed','fast','pinned','mmap','reserve'] as const;
const vaes=['--fp32-vae','--bf16-vae','--cpu-vae'];
const unets=['--bf16-unet','--fp16-unet'];
const caches=['--cache-classic','--cache-none'];
const fast=['fp16_accumulation','fp8_matrix_mult','autotune'];
const advancedSwitches=['--fp16-text-enc','--fp16-intermediates','--disable-smart-memory','--disable-dynamic-vram','--disable-pinned-memory','--disable-mmap'];
const partnerFlag='--disable-partner-nodes';
// Flag/feature → venv package it needs; mirrors native `PACKAGES`.
const needs:Record<string,string>={'--use-sage-attention':'sageattention','--use-flash-attention':'flash_attn'};

/** Backend: startup optimizations for the owned backend; applying restarts it (never during a job). */
export function StartupPanel({root,onRestart}:{root:string;onRestart:()=>void}){
 const {t}=useI18n();const native=isTauri();
 const [value,setValue]=useState<Startup|null>(null);const [presets,setPresets]=useState<Record<Preset,Startup>|null>(null);const [saved,setSaved]=useState('');const [packages,setPackages]=useState<string[]>([]);const [coreFlag,setCoreFlag]=useState(false);const [amd,setAmd]=useState(false);
 const [busy,setBusy]=useState(false);const [message,setMessage]=useState('');const [error,setError]=useState('');const live=useRef(true);
 useEffect(()=>{live.current=true;if(!native)return;invoke<{startup:Startup;packages:string[];presets:Record<Preset,Startup>;partner_flag:boolean;amd?:boolean}>('native_startup_read',{root}).then(s=>{if(!live.current)return;setValue(s.startup);setSaved(JSON.stringify(s.startup));setPackages(s.packages);setPresets(s.presets);setCoreFlag(s.partner_flag);setAmd(s.amd===true);},e=>{if(live.current)setError(String(e));});return()=>{live.current=false;};},[native,root]);
 if(!value||!presets)return <section className="aio-detail startup-panel" aria-label={t('startup.title')}><h3>{t('startup.title')}</h3><p className="aio-help">{error||t(native?'startup.loading':'downloads.browser')}</p></section>;
 // A preset is stored by name and resolved natively per GPU; the controls show its resolution, and any edit turns it into Custom.
 const shown:Startup=value.preset?presets[value.preset]:value;
 const edit=(next:Omit<Startup,'preset'>)=>setValue(next);
 const missing=(id:string)=>!!needs[id]&&!packages.includes(needs[id]);
 const note=(id:string)=>missing(id)?t('startup.needs',{package:needs[id]}):'';
 const group=(list:string[])=>shown.flags.find(f=>list.includes(f))??'';
 const setGroup=(list:string[],flag:string)=>edit({...shown,flags:[...shown.flags.filter(f=>!list.includes(f)),...(flag?[flag]:[])]});
 const toggle=(flag:string,on:boolean)=>edit({...shown,flags:on?[...shown.flags,flag]:shown.flags.filter(f=>f!==flag)});
 // A saved Sage choice still shows, so the picker never hides what the backend runs.
 const offered=(f:string)=>f!=='--use-sage-attention'||!amd||AMD_SAGE_OFFERED||shown.flags.includes(f);
 const select=(id:string,list:string[],labels:string)=><label className="startup-field" data-startup-field={id}><span>{t(`startup.${id}`)}</span><select value={group(list)} onChange={e=>setGroup(list,e.target.value)}><option value="">{t('startup.default')}</option>{list.filter(offered).map(f=><option key={f} value={f} disabled={missing(f)&&group(list)!==f}>{t(`startup.${labels}.${f.slice(2)}`)}{note(f)&&` · ${note(f)}`}</option>)}</select></label>;
 const check=(flag:string)=><label key={flag} className="download-check" title={flag} data-startup-check={flag.slice(2)}><input type="checkbox" checked={shown.flags.includes(flag)} onChange={e=>toggle(flag,e.target.checked)}/><span>{t(`startup.flag.${flag.slice(2)}`)}</span></label>;
 const cache=shown.cacheLru?'lru':group(caches);
 const apply=async()=>{
  if(busy)return;setBusy(true);setError('');setMessage('');
  try{
   const next=await invoke<Startup>('native_startup_write',{root,startup:value});if(!live.current)return;
   setValue(next);setSaved(JSON.stringify(next));
   if(await generationActive())setMessage(t('startup.jobRunning'));
   else{onRestart();setMessage(t('startup.applied'));}
  }catch(e){if(live.current)setError(String(e));}finally{if(live.current)setBusy(false);}
 };
 return <section className="aio-detail startup-panel" aria-label={t('startup.title')}>
  <h3>{t('startup.title')}</h3>
  <p className="aio-help">{t('startup.help')}</p>
  <div className="startup-presets" role="group" aria-label={t('startup.preset')} data-startup-presets>{presetIds.map(id=><button key={id} type="button" className="logs-chip" aria-pressed={value.preset===id} title={t(`startup.preset.${id}.help`)} onClick={()=>setValue({preset:id,flags:[],fast:[],disablePartnerNodes:value.disablePartnerNodes})}>{t(`startup.preset.${id}`)}</button>)}<span className="aio-help">{t(value.preset?`startup.preset.${value.preset}.help`:'startup.preset.custom')}</span></div>
  {select('attention',attention,'attn')}
  <fieldset className="startup-group" data-startup-group="fast"><legend>{t('startup.fast')}</legend>
   {fast.map(f=><label key={f} className="download-check" title={`--fast ${f}`} data-startup-fast={f}><input type="checkbox" checked={shown.fast.includes(f)} disabled={missing(f)&&!shown.fast.includes(f)} onChange={e=>edit({...shown,fast:e.target.checked?[...shown.fast,f]:shown.fast.filter(x=>x!==f)})}/><span>{t(`startup.fast.${f}`)}{note(f)&&<small>{` · ${note(f)}`}</small>}</span></label>)}
   <p className="aio-help">{t('startup.fastHelp')}</p>
  </fieldset>
  <fieldset className="startup-group" data-startup-group="vram"><legend>{t('startup.vram')}</legend>
   {check('--highvram')}<p className="aio-help">{t('startup.highvramHelp')}</p>
   <label className="startup-field" data-startup-field="reserveVram"><span>{t('startup.reserveVram')}</span><NumberField min={0} max={128} step={0.25} text={shown.reserveVram===undefined?'':String(shown.reserveVram)} placeholder={t('startup.default')} onCommit={n=>edit({...shown,reserveVram:n>0&&n<=128?n:undefined})}/></label>
  </fieldset>
  <fieldset className="startup-group" data-startup-partner-nodes><legend>{t('startup.partner')}</legend>
   {/* Saved as absent = the paid API nodes stay disabled; only an explicit false keeps them, and a preset never resets that choice. */}
   <label className="download-check" title={partnerFlag}><input type="checkbox" checked={value.disablePartnerNodes??true} disabled={!coreFlag} onChange={e=>setValue({...value,disablePartnerNodes:e.target.checked})}/><span>{t('startup.partnerNodes')}</span></label>
   <p className="aio-help">{coreFlag?t('startup.partnerHelp'):t('startup.partnerUnsupported')}</p>
  </fieldset>
  {select('vae',vaes,'vaes')}<p className="aio-help">{t('startup.vaeHelp')}</p>
  <details className="startup-advanced" data-startup-advanced><summary>{t('startup.advanced')}</summary>
   {select('unet',unets,'unets')}
   {advancedSwitches.map(check)}
   <label className="startup-field" data-startup-field="cache"><span>{t('startup.cache')}</span><select value={cache} onChange={e=>{const v=e.target.value;edit({...shown,flags:shown.flags.filter(f=>!caches.includes(f)).concat(caches.includes(v)?[v]:[]),cacheLru:v==='lru'?shown.cacheLru??16:undefined});}}><option value="">{t('startup.cache.ram')}</option><option value="--cache-classic">{t('startup.cache.classic')}</option><option value="--cache-none">{t('startup.cache.none')}</option><option value="lru">{t('startup.cache.lru')}</option></select></label>
   {cache==='lru'&&<label className="startup-field" data-startup-field="cacheLru"><span>{t('startup.cacheLru')}</span><NumberField min={1} max={10000} step={1} text={String(shown.cacheLru)} onCommit={n=>{if(Number.isSafeInteger(n))edit({...shown,cacheLru:n});}}/></label>}
  </details>
  {amd&&<details className="startup-advanced" data-startup-amd-advice><summary>{t('startup.amd.title')}</summary>
   <p className="aio-help" title={t('startup.amd.helpWhy')}>{t('startup.amd.help')}</p>
   <ul>{amdAdvice.map(id=>{const rdna4=presets?.speed.flags.includes('--use-ck-attention')??false;
    const label=id==='speed'?t('startup.preset.speed'):id==='fast'?'--fast':id==='pinned'?t('startup.flag.disable-pinned-memory'):id==='mmap'?t('startup.flag.disable-mmap'):t('startup.reserveVram');
    const when=id==='speed'?t(rdna4?'startup.amd.when.yes':'startup.amd.when.same'):id==='fast'?t('startup.amd.when.no'):t(`startup.amd.when.${id}`);
    const why=t(id==='speed'?(rdna4?'startup.amd.why.speed4':'startup.amd.why.speed3'):`startup.amd.why.${id}`);
    return <li key={id} className="aio-help" data-startup-amd-tip={id} title={why}><strong>{label}:</strong> {when}</li>;})}</ul>
  </details>}
  <div className="aio-actions"><button type="button" className="aio-confirm-button" data-startup-apply disabled={!native||busy||JSON.stringify(value)===saved} onClick={()=>void apply()}>{t('startup.apply')}</button></div>
  {message&&<p className="aio-help" role="status">{message}</p>}
  {error&&<p className="aio-error" role="alert">{error}</p>}
 </section>;
}
