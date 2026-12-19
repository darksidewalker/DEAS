import {useEffect,useId,useRef,useState} from 'react';
import {useI18n} from '../../i18n/I18nProvider';
import {StartupPanel} from '../../features/settings/StartupPanel';
import {AgentApiPanel} from '../../features/settings/AgentApiPanel';
import {MemoryPanel} from '../../features/settings/MemoryPanel';
import {LlmPanel} from '../../features/llm/LlmPanel';
import {AuthPanel} from '../../features/downloads/DownloadPluginPanel';

const panels=['startup','memory','llm','auth','agentApi'] as const;
type Panel=typeof panels[number];
/** Visit lazily, then retain drafts while choosing another panel or top-level tab. */
export function BackendPanels({root,modelsDir,onRestart,onAuthChange,llmSetupRequest=0,panelRequest}:{llmSetupRequest?:number;panelRequest?:{panel:Panel;nonce:number}|null;root:string;modelsDir?:string;onRestart:()=>void;onAuthChange:()=>void}){
 const {t}=useI18n(),id=useId();
 const [active,setActive]=useState<Panel>(root?'startup':'auth');
 useEffect(()=>{if(llmSetupRequest){setActive('llm');}},[llmSetupRequest]);
 // Global search selects a pane without mounting any of its controls.
 useEffect(()=>{if(panelRequest)setActive(panelRequest.panel);},[panelRequest?.nonce]);
 const selected=root||active==='llm'||active==='agentApi'||active==='memory'?active:'auth',visited=useRef(new Set<Panel>());visited.current.add(selected);
 const labels={startup:t('startup.title'),memory:t('memory.title'),llm:t('llm.title'),auth:t('downloads.auth'),agentApi:t('agentApi.title')};
 // ROOT-INDEPENDENT PANES (owner ruling 2026-12-15, B-11b): `llm` and `agentApi` stay reachable without an installed root - the LLM pane shows its setup guidance, and the agent plane's operator files live in app-data, not in a backend environment, so its tab opens its own pane. (The pre-ruling truth, LEG AF2-M18c D-3, coalesced every non-`llm` choice to `auth` while `root` was empty, so the agentApi tab showed AUTH and `<AgentApiPanel/>` never mounted.) Every other choice still coalesces to `auth` without a root; only `startup` is disabled.
 return <div className="backend-panels">
  <div className="backend-panel-menu" role="tablist" aria-label={t('setup.backendPanels')} aria-orientation="vertical" onKeyDown={e=>{
   if(!['ArrowUp','ArrowDown','Home','End'].includes(e.key))return;e.preventDefault();
   const enabled=panels.filter(p=>root||p!=='startup'),index=enabled.indexOf(selected);
   const next=e.key==='Home'?enabled[0]:e.key==='End'?enabled[enabled.length-1]:enabled[(index+(e.key==='ArrowDown'?1:enabled.length-1))%enabled.length];
   setActive(next);e.currentTarget.querySelector<HTMLButtonElement>(`[data-backend-panel="${next}"]`)?.focus();
  }}>
   {panels.map(panel=><button key={panel} type="button" role="tab" className="aio-tab backend-menu-item" data-backend-panel={panel} id={`${id}-tab-${panel}`} aria-controls={`${id}-pane-${panel}`} aria-selected={selected===panel} tabIndex={selected===panel?0:-1} disabled={!root&&panel==='startup'} title={!root&&panel==='startup'?t('setup.backendPanels.requiresInstall'):undefined} onClick={()=>setActive(panel)}>{labels[panel]}</button>)}
  </div>
  <div className="backend-panel-content">
   {selected==='llm'&&llmSetupRequest>0&&<p role="status" className="aio-help">{t('forge.setup.required')}</p>}
   {selected==='llm'&&!root&&<p className="aio-help">{t('forge.setup.environment')}</p>}
   {panels.map(panel=><div key={panel} className="aio-detail backend-pane" role="tabpanel" tabIndex={0} id={`${id}-pane-${panel}`} aria-labelledby={`${id}-tab-${panel}`} hidden={selected!==panel}>
    {visited.current.has(panel)&&<>
     {panel==='startup'&&root&&<StartupPanel key={root} root={root} onRestart={onRestart}/>}
     {panel==='llm'&&root&&<LlmPanel key={modelsDir??''} root={root}/>}
     {panel==='auth'&&<div className="backend-auth"><h3>{labels.auth}</h3><AuthPanel embedded onChange={onAuthChange}/></div>}
     {panel==='agentApi'&&<AgentApiPanel/>}
     {panel==='memory'&&<MemoryPanel/>}
    </>}
   </div>)}
  </div>
 </div>;
}
